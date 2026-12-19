//! Small monochrome toolbar glyphs and file type marks on a 16-point grid.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Menu,
    Back,
    Forward,
    Down,
    Right,
    Folder,
    Branch,
    Search,
    Outline,
    Package,
    Run,
    Build,
    Check,
    Stop,
    Terminal,
    Output,
    Refresh,
    Settings,
    More,
    Hide,
    Close,
    Copy,
    Maximize,
    Restore,
    Lock,
    File,
    Rust,
    Markdown,
    Config,
    Ignore,
    Test,
    Add,
    Collapse,
    Locate,
}

pub fn file_icon(path: &Path) -> Icon {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("rs") => Icon::Rust,
        Some("toml" | "lock") => Icon::Package,
        Some("md") => Icon::Markdown,
        Some("json" | "yaml" | "yml") => Icon::Config,
        _ if path.ends_with(".gitignore") => Icon::Ignore,
        _ => Icon::File,
    }
}

pub fn file_mark(ui: &Ui, p: Pos2, icon: Icon) {
    let color = match icon {
        Icon::Rust | Icon::Package => {
            if ui.visuals().dark_mode {
                Color32::from_rgb(223, 144, 92)
            } else {
                Color32::from_rgb(185, 89, 31)
            }
        }
        Icon::Markdown => Color32::from_rgb(83, 147, 249),
        Icon::Config => Color32::from_rgb(181, 155, 90),
        Icon::Run | Icon::Check | Icon::Test => super::chrome::green(ui),
        _ => super::chrome::ink(ui),
    };
    draw(ui.painter(), p, icon, color);
}

pub fn draw(p: &Painter, c: Pos2, icon: Icon, color: Color32) {
    use Icon::*;
    let s = Stroke::new(1.3_f32, color);
    let thin = Stroke::new(1.0_f32, color);
    let at = |x, y| c.round() + vec2(x, y);
    let line = |a, b| {
        p.line_segment([a, b], s);
    };
    let path = |points: &[(f32, f32)]| {
        p.add(Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            s,
        ));
    };
    let rect = |x, y, w, h, r| {
        p.rect_stroke(Rect::from_min_size(at(x, y), vec2(w, h)), r, s);
    };
    let ring = |x, y, r| {
        p.circle_stroke(at(x, y), r, s);
    };
    match icon {
        Menu => {
            for y in [-5., 0., 5.] {
                line(at(-7., y), at(7., y));
            }
        }
        Back | Forward => {
            let f = if icon == Back { 1. } else { -1. };
            line(at(-7., 0.), at(7., 0.));
            path(&[(-f, -6.), (-7. * f, 0.), (-f, 6.)]);
        }
        Down => path(&[(-4., -2.), (0., 2.), (4., -2.)]),
        Right => path(&[(-2., -4.), (2., 0.), (-2., 4.)]),
        Folder => {
            let points = vec![
                at(-7., 5.),
                at(-7., -5.),
                at(-6., -6.),
                at(-2., -6.),
                at(0., -4.),
                at(6., -4.),
                at(7., -3.),
                at(7., 5.),
                at(6., 6.),
                at(-6., 6.),
            ];
            p.rect_filled(
                Rect::from_min_max(at(-7., -4.), at(7., 6.)),
                1.,
                color.gamma_multiply(0.14),
            );
            p.add(Shape::closed_line(points, thin));
        }
        Branch => {
            ring(-4., -6., 2.);
            ring(-4., 6., 2.);
            ring(5., -4., 2.);
            line(at(-4., -4.), at(-4., 4.));
            path(&[(-4., 3.), (-2., 1.), (3., 0.), (5., -2.)]);
        }
        Search => {
            ring(-1., -1., 6.);
            line(at(3., 3.), at(8., 8.));
        }
        Outline => {
            rect(-7., -7., 5., 5., 1.);
            rect(1., -3., 6., 4., 1.);
            rect(1., 4., 6., 4., 1.);
            path(&[(-5., -2.), (-5., 6.), (1., 6.)]);
            line(at(-5., -1.), at(1., -1.));
        }
        Package => {
            p.add(Shape::closed_line(
                vec![
                    at(0., -7.),
                    at(7., -3.5),
                    at(7., 3.5),
                    at(0., 7.),
                    at(-7., 3.5),
                    at(-7., -3.5),
                ],
                s,
            ));
            path(&[(-7., -3.5), (0., 0.), (7., -3.5)]);
            line(at(0., 0.), at(0., 7.));
            line(at(-3.5, -5.25), at(3.5, -1.75));
        }
        Run | Output => {
            let n = if icon == Run { 1. } else { 0.55 };
            p.add(Shape::closed_line(
                vec![at(-5. * n, -7. * n), at(7. * n, 0.), at(-5. * n, 7. * n)],
                s,
            ));
            if icon == Output {
                ring(0., 0., 8.);
            }
        }
        Build => {
            path(&[(-6., 6.), (2., -2.), (0., -4.), (-8., 4.), (-6., 6.)]);
            path(&[(-2., -6.), (1., -7.), (7., -1.), (5., 1.), (-2., -6.)]);
        }
        Check => path(&[(-7., 0.), (-2., 5.), (7., -5.)]),
        Stop => rect(-5.5, -5.5, 11., 11., 2.),
        Terminal => {
            rect(-8., -6., 16., 12., 2.);
            path(&[(-5., -3.), (-2., 0.), (-5., 3.)]);
            line(at(0., 3.), at(5., 3.));
        }
        Refresh => {
            use std::f32::consts::TAU;
            let arc = (0..=24)
                .map(|i| {
                    let a = TAU * (i as f32 / 28. - 0.02);
                    at(6. * a.cos(), 6. * a.sin())
                })
                .collect();
            p.add(Shape::line(arc, s));
            path(&[(3., -8.), (4., -4.), (0., -4.)]);
        }
        Settings => {
            let gear = (0..32)
                .map(|i| {
                    let a = std::f32::consts::TAU * (i as f32 + 0.5) / 32.;
                    let r = if i % 4 == 0 || i % 4 == 3 { 8. } else { 6. };
                    at(r * a.cos(), r * a.sin())
                })
                .collect();
            p.add(Shape::closed_line(gear, s));
            ring(0., 0., 2.5);
        }
        More => {
            for y in [-5., 0., 5.] {
                p.circle_filled(at(0., y), 1.25, color);
            }
        }
        Hide => line(at(-5., 0.), at(5., 0.)),
        Close => {
            line(at(-4., -4.), at(4., 4.));
            line(at(-4., 4.), at(4., -4.));
        }
        Maximize => rect(-5., -5., 10., 10., 1.),
        Copy | Restore => {
            rect(-6., -3., 9., 9., 1.);
            path(&[(-3., -5.), (-3., -6.), (6., -6.), (6., 3.), (5., 3.)]);
        }
        Lock => {
            rect(-6., -1., 12., 8., 1.5);
            path(&[
                (-3.5, -1.),
                (-3.5, -5.),
                (-2., -7.),
                (2., -7.),
                (3.5, -5.),
                (3.5, -1.),
            ]);
            line(at(0., 2.), at(0., 4.));
        }
        File => {
            for (y, x) in [(-4., 6.), (0., 3.), (4., 5.)] {
                line(at(-6., y), at(x, y));
            }
        }
        Rust => {
            let points = (0..24)
                .map(|i| {
                    let a = std::f32::consts::TAU * i as f32 / 24.;
                    let r = if i % 2 == 0 { 7.8 } else { 6.2 };
                    at(r * a.cos(), r * a.sin())
                })
                .collect();
            p.add(Shape::closed_line(points, thin));
            path(&[
                (-2., 3.),
                (-2., -3.),
                (1., -3.),
                (2., -2.),
                (2., -1.),
                (1., 0.),
                (-2., 0.),
            ]);
            line(at(0., 0.), at(2.5, 3.));
        }
        Markdown => {
            path(&[(-7., 4.), (-7., -4.), (-3., 1.), (1., -4.), (1., 4.)]);
            path(&[(3., 1.), (5., 4.), (7., 1.)]);
            line(at(5., -4.), at(5., 4.));
        }
        Config => {
            for f in [-1., 1.] {
                path(&[
                    (6. * f, -6.),
                    (4. * f, -6.),
                    (3. * f, -1.),
                    (1. * f, 0.),
                    (3. * f, 1.),
                    (4. * f, 6.),
                    (6. * f, 6.),
                ]);
            }
        }
        Ignore => {
            ring(0., 0., 6.);
            line(at(-4., 4.), at(4., -4.));
        }
        Test => {
            line(at(-4., -7.), at(4., -7.));
            path(&[
                (-2., -7.),
                (-2., -2.),
                (-6., 5.),
                (-5., 6.),
                (5., 6.),
                (6., 5.),
                (2., -2.),
                (2., -7.),
            ]);
            line(at(-4., 2.), at(4., 2.));
        }
        Add => {
            line(at(-6., 0.), at(6., 0.));
            line(at(0., -6.), at(0., 6.));
        }
        Collapse => {
            path(&[(-4., -7.), (0., -3.), (4., -7.)]);
            path(&[(-4., 7.), (0., 3.), (4., 7.)]);
        }
        Locate => {
            ring(0., 0., 5.5);
            p.circle_filled(at(0., 0.), 1.7, color);
            for i in [-1., 1.] {
                line(at(0., i * 5.), at(0., i * 8.));
                line(at(i * 5., 0.), at(i * 8., 0.));
            }
        }
    }
}

// Sample the same mark for the OS window icon and the 22 pt toolbar texture.
pub fn app_icon() -> IconData {
    const SIZE: u32 = 88;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let p = pos2((x as f32 + 0.5) / 4., (y as f32 + 0.5) / 4.);
            let inside = p.distance(p.clamp(pos2(5., 5.), pos2(17., 17.))) <= 5.;
            // Chisel-cut F with a four-point spark.
            let stem = (5.0..8.25).contains(&p.x) && (5.0..18.).contains(&p.y);
            let bar = |top: f32, end: f32| {
                (top..top + 3.).contains(&p.y) && (5.0..end - (p.y - top) * 0.6).contains(&p.x)
            };
            let spark = (p.x - 15.5).abs().sqrt() + (p.y - 14.75).abs().sqrt() < 1.95;
            rgba.extend_from_slice(if spark {
                &[255, 195, 111, 255]
            } else if stem || bar(5., 18.) || bar(10., 13.5) {
                &[255, 134, 76, 255]
            } else if inside {
                &[21, 21, 25, 255]
            } else {
                &[0, 0, 0, 0]
            });
        }
    }
    IconData {
        rgba,
        width: SIZE,
        height: SIZE,
    }
}
