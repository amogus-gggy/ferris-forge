use super::*;
use bincode::Options;
use epaint::{textures::TexturesDelta, Mesh, Primitive};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    process::Stdio,
    sync::mpsc::{channel, Receiver, Sender},
};

const HELLO: &[u8] = b"FORGE/1\n";
const LIMIT: usize = 64 << 20;

#[derive(serde::Serialize, serde::Deserialize)]
struct FrameData {
    textures: TexturesDelta,
    meshes: Vec<(Rect, Mesh)>,
    cursor: CursorIcon,
    copied: String,
    done: bool,
}

fn send(w: &mut impl Write, value: &impl serde::Serialize) -> io::Result<()> {
    let data = bincode::options()
        .with_limit(LIMIT as u64)
        .serialize(value)
        .map_err(io::Error::other)?;
    let bytes = lz4_flex::compress_prepend_size(&data);
    w.write_all(&(bytes.len() as u32).to_le_bytes())?;
    w.write_all(&bytes)?;
    w.flush()
}
fn receive<T: serde::de::DeserializeOwned>(r: &mut impl Read) -> io::Result<T> {
    let mut size = [0; 4];
    r.read_exact(&mut size)?;
    let n = u32::from_le_bytes(size) as usize;
    if !(4..=LIMIT).contains(&n) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; n];
    r.read_exact(&mut bytes)?;
    if u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let data = lz4_flex::decompress_size_prepended(&bytes).map_err(io::Error::other)?;
    bincode::options()
        .with_limit(LIMIT as u64)
        .deserialize(&data)
        .map_err(io::Error::other)
}

fn remote_picker(ide: &mut Ide, ctx: &Context) {
    let Some((folder, path)) = &mut ide.remote.picker else {
        return;
    };
    let mut visible = true;
    let mut selected = None;
    Window::new(if *folder {
        "Open remote folder"
    } else {
        "Open remote file"
    })
    .open(&mut visible)
    .collapsible(false)
    .show(ctx, |ui| {
        ui.text_edit_singleline(path);
        let p = Path::new(path);
        if ui
            .add_enabled(
                p.is_absolute() && if *folder { p.is_dir() } else { p.is_file() },
                Button::new("Open"),
            )
            .clicked()
        {
            selected = p.canonicalize().ok();
        }
    });
    if !visible || selected.is_some() {
        ide.remote.picker = None;
    }
    if let Some(p) = selected {
        if p.is_file() && p.starts_with(ide.root_path()) {
            ide.open(p, 0)
        } else {
            ide.open_project(p)
        }
    }
}

pub fn serve() -> io::Result<()> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(2)
            .ok_or(io::ErrorKind::InvalidInput)?,
    );
    if !root.is_dir() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let ctx = Context::default();
    chrome::install_fonts(&ctx);
    let mut ide = Ide::new(Some(root));
    ide.remote.headless = true;
    ide.plugins = plugins::Plugins::start(std::env::current_exe()?.with_file_name("plugins"));
    let mut output = io::stdout().lock();
    let mut input = io::stdin().lock();
    output.write_all(HELLO)?;
    output.flush()?;
    loop {
        let raw: RawInput = match receive(&mut input) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            other => other?,
        };
        let frame = ctx.run(raw, |ctx| {
            ide.draw(ctx);
            remote_picker(&mut ide, ctx);
        });
        let meshes = ctx
            .tessellate(frame.shapes, frame.pixels_per_point)
            .into_iter()
            .filter_map(|p| match p.primitive {
                Primitive::Mesh(m) => Some((p.clip_rect, m)),
                _ => None,
            })
            .collect();
        let done = ide.root.is_none() || ide.close_requested;
        send(
            &mut output,
            &FrameData {
                textures: frame.textures_delta,
                meshes,
                cursor: frame.platform_output.cursor_icon,
                copied: frame.platform_output.copied_text,
                done,
            },
        )?;
        if done {
            break;
        }
    }
    Ok(())
}

fn exchange(
    mut cmd: Command,
    script: String,
    rx: Receiver<RawInput>,
    tx: &Sender<io::Result<FrameData>>,
    ctx: &Context,
) -> io::Result<()> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut errors = child.stderr.take().unwrap();
    let log = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut errors).take(4096).read_to_end(&mut buf);
        let _ = io::copy(&mut errors, &mut io::sink());
        String::from_utf8_lossy(&buf).into_owned()
    });
    let result = (|| {
        let mut w = child.stdin.take().unwrap();
        let mut r = child.stdout.take().unwrap();
        w.write_all(script.as_bytes())?;
        let mut hello = [0; 8];
        r.read_exact(&mut hello)?;
        if hello != HELLO {
            return Err(io::Error::other("Incompatible backend"));
        }
        for raw in rx {
            send(&mut w, &raw)?;
            let frame: FrameData = receive(&mut r)?;
            let done = frame.done;
            if tx.send(Ok(frame)).is_err() {
                break;
            }
            ctx.request_repaint();
            if done {
                break;
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result.map_err(|e| io::Error::other(format!("{e} {}", log.join().unwrap_or_default())))
}

pub struct Client {
    tx: Sender<RawInput>,
    rx: Receiver<io::Result<FrameData>>,
    busy: bool,
    last: Instant,
    pending: Option<RawInput>,
    textures: HashMap<TextureId, TextureHandle>,
    meshes: Vec<(Rect, Mesh)>,
    cursor: CursorIcon,
    error: Option<String>,
}

impl Client {
    pub fn start(ctx: Context) -> io::Result<Self> {
        let target: remote::Target = serde_json::from_reader(io::stdin().lock())?;
        let (cmd, script) = target.prepare().map_err(io::Error::other)?;
        let (tx, input) = channel();
        let (output, rx) = channel();
        std::thread::spawn(move || {
            if let Err(e) = exchange(cmd, script, input, &output, &ctx) {
                let _ = output.send(Err(e));
                ctx.request_repaint();
            }
        });
        Ok(Self {
            tx,
            rx,
            busy: false,
            last: Instant::now(),
            pending: None,
            textures: HashMap::new(),
            meshes: vec![],
            cursor: CursorIcon::Default,
            error: None,
        })
    }
    fn apply(&mut self, ctx: &Context, frame: FrameData) {
        if frame.done {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if !frame.copied.is_empty() {
            ctx.copy_text(frame.copied);
        }
        self.cursor = frame.cursor;
        for (id, d) in frame.textures.set {
            if let Some(pos) = d.pos {
                if let Some(t) = self.textures.get_mut(&id) {
                    t.set_partial(pos, d.image, d.options);
                }
            } else {
                self.textures
                    .insert(id, ctx.load_texture("workspace", d.image, d.options));
            }
        }
        self.meshes = frame
            .meshes
            .into_iter()
            .filter_map(|(rect, mut mesh)| {
                mesh.texture_id = self.textures.get(&mesh.texture_id)?.id();
                mesh.is_valid().then_some((rect, mesh))
            })
            .collect();
        for id in frame.textures.free {
            self.textures.remove(&id);
        }
    }
}
impl eframe::App for Client {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if let Ok(reply) = self.rx.try_recv() {
            self.busy = false;
            match reply {
                Ok(frame) => self.apply(ctx, frame),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if self.error.is_some() || self.meshes.is_empty() {
            CentralPanel::default().show(ctx, |ui| {
                ui.label(
                    self.error
                        .as_deref()
                        .unwrap_or("Connecting to workspace..."),
                );
            });
            if self.error.is_some() {
                return;
            }
        }
        let mut raw = ctx.input(|i| i.raw.clone());
        raw.dropped_files.clear();
        raw.hovered_files.clear();
        raw.screen_rect = Some(ctx.screen_rect());
        if let Some(prev) = &mut self.pending {
            prev.append(raw)
        } else {
            self.pending = Some(raw)
        }
        if !self.busy
            && (self.meshes.is_empty()
                || self.last.elapsed() >= Duration::from_millis(100)
                || self.pending.as_ref().is_some_and(|r| !r.events.is_empty()))
        {
            self.last = Instant::now();
            self.busy = self.tx.send(self.pending.take().unwrap()).is_ok();
        }
        ctx.set_cursor_icon(self.cursor);
        let painter = ctx.layer_painter(LayerId::background());
        for (rect, mesh) in &self.meshes {
            painter.with_clip_rect(*rect).add(Shape::mesh(mesh.clone()));
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

#[cfg(all(test, windows))]
pub fn probe(cmd: Command, script: String) {
    let (tx, rx) = channel();
    let (out, frames) = channel();
    let worker = std::thread::spawn(move || exchange(cmd, script, rx, &out, &Context::default()));
    for i in 0..3 {
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 650.))),
            ..Default::default()
        };
        raw.events
            .push(Event::PointerMoved(pos2(100., 100. + i as f32)));
        tx.send(raw).unwrap();
        let frame = frames
            .recv_timeout(Duration::from_secs(45))
            .unwrap()
            .unwrap();
        if i == 0 {
            assert!(!frame.textures.set.is_empty());
        }
        assert!(!frame.meshes.is_empty());
    }
    drop(tx);
    worker.join().unwrap().unwrap();
}
