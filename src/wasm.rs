//! Core Wasm only. No imports, WASI, filesystem or process access.
//! Each installed plugin owns its Store, including its regexes and scratch buffers.
use crate::plugins::Span;
use std::sync::{Arc, LazyLock, Mutex};
use wasmtime::{
    Cache, Config, Engine, Instance, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
    TypedFunc,
};

pub type Guest = Arc<Mutex<Runtime>>;
type Result<T> = std::result::Result<T, String>;
const MIB: usize = 1024 * 1024;
const MAX_MESSAGE: usize = 32 * MIB;
const CALL_FUEL: u64 = 2_000_000_000;

fn error(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

static ENGINE: LazyLock<Result<Engine>> = LazyLock::new(|| {
    let mut config = Config::new();
    config.consume_fuel(true).wasm_multi_memory(false);
    // A read-only home or missing cache directory should not prevent startup.
    config.cache(Cache::from_file(None).ok());
    Engine::new(&config).map_err(error)
});

pub struct Runtime {
    store: Store<StoreLimits>,
    instance: Instance,
    memory: Memory,
    reserve: TypedFunc<u32, u32>,
    highlight: Option<TypedFunc<u32, u64>>,
}

impl Runtime {
    pub fn load(bytes: &[u8]) -> Result<(Self, forge_plugin::Manifest)> {
        let engine = ENGINE.as_ref().map_err(Clone::clone)?;
        let module = Module::from_binary(engine, bytes).map_err(error)?;
        if module.imports().next().is_some() {
            return Err("Plugins must be self-contained (no imports)".into());
        }
        let limits = StoreLimitsBuilder::new()
            .memory_size(192 * MIB)
            .tables(2)
            .table_elements(65536)
            .memories(1)
            .instances(1)
            .build();
        let mut store = Store::new(engine, limits);
        store.limiter(|s| s);
        store.set_fuel(10_000_000).map_err(error)?;
        let instance = Instance::new(&mut store, &module, &[]).map_err(error)?;
        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or("Missing memory")?;
        let reserve = instance
            .get_typed_func(&mut store, "forge_reserve_v2")
            .map_err(error)?;
        let highlight = if instance
            .get_export(&mut store, "forge_highlight_v2")
            .is_some()
        {
            Some(
                instance
                    .get_typed_func(&mut store, "forge_highlight_v2")
                    .map_err(error)?,
            )
        } else {
            None
        };
        let mut runtime = Self {
            store,
            instance,
            memory,
            reserve,
            highlight,
        };
        let packed = runtime.invoke("forge_manifest_v2")?;
        let info: forge_plugin::Manifest =
            serde_json::from_slice(runtime.output(packed, 65536)?).map_err(error)?;
        if !info.actions.is_empty() {
            runtime.endpoint("forge_action_v2")?;
        }
        if info.git {
            runtime.endpoint("forge_git_plan_v2")?;
            runtime.endpoint("forge_git_status_v2")?;
        }
        Ok((runtime, info))
    }
    pub fn highlights(&self) -> bool {
        self.highlight.is_some()
    }

    fn endpoint(&mut self, name: &str) -> Result<TypedFunc<(), u64>> {
        self.instance
            .get_typed_func(&mut self.store, name)
            .map_err(error)
    }
    fn invoke(&mut self, name: &str) -> Result<u64> {
        self.endpoint(name)?
            .call(&mut self.store, ())
            .map_err(error)
    }
    fn input(&mut self, len: usize) -> Result<&mut [u8]> {
        if len > MAX_MESSAGE {
            return Err("Plugin input too large".into());
        }
        self.store.set_fuel(CALL_FUEL).map_err(error)?;
        let start = self
            .reserve
            .call(&mut self.store, len as u32)
            .map_err(error)? as usize;
        self.memory
            .data_mut(&mut self.store)
            .get_mut(start..)
            .and_then(|b| b.get_mut(..len))
            .ok_or_else(|| "Invalid plugin input range".into())
    }
    fn output(&self, packed: u64, max: usize) -> Result<&[u8]> {
        let start = packed as u32 as usize;
        let len = (packed >> 32) as usize;
        if len > max {
            return Err("Plugin output too large".into());
        }
        self.memory
            .data(&self.store)
            .get(start..)
            .and_then(|b| b.get(..len))
            .ok_or_else(|| "Invalid plugin output range".into())
    }
    pub fn request<I: serde::Serialize, O: serde::de::DeserializeOwned>(
        &mut self,
        name: &str,
        data: &I,
    ) -> Result<O> {
        let bytes = serde_json::to_vec(data).map_err(error)?;
        self.input(bytes.len())?.copy_from_slice(&bytes);
        let packed = self.invoke(name)?;
        serde_json::from_slice(self.output(packed, MAX_MESSAGE)?).map_err(error)
    }
    pub fn spans(&mut self, ext: &str, src: &str, spans: &mut Vec<Span>) -> Result<()> {
        let Some(highlight) = self.highlight.clone() else {
            return Ok(());
        };
        let input = self.input(ext.len() + src.len())?;
        input[..ext.len()].copy_from_slice(ext.as_bytes());
        input[ext.len()..].copy_from_slice(src.as_bytes());
        let packed = highlight
            .call(&mut self.store, ext.len() as u32)
            .map_err(error)?;
        let bytes = self.output(packed, src.len().saturating_mul(12).min(MAX_MESSAGE))?;
        if bytes.len() % 12 != 0 {
            return Err("Incomplete span".into());
        }
        for chunk in bytes.chunks_exact(12) {
            let word = |i| u32::from_le_bytes(chunk[i..i + 4].try_into().unwrap());
            let (a, b, color) = (word(0) as usize, word(4) as usize, word(8));
            if a >= b
                || src.get(a..b).is_none()
                || !(1..=13).contains(&color)
                || spans.len() >= src.len()
            {
                return Err("Invalid highlight span".into());
            }
            spans.push((a, b, color));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn guest(imports: &str, manifest: &str, highlight: &str) -> Vec<u8> {
        wat::parse_str(format!(
            r#"(module
            {imports}
            (memory (export "memory") 1)
            (data (i32.const 0) "{{}}")
            (func (export "forge_manifest_v2") (result i64) {manifest})
            (func (export "forge_reserve_v2") (param i32) (result i32) i32.const 64)
            (func (export "forge_highlight_v2") (param i32) (result i64) {highlight})
        )"#
        ))
        .unwrap()
    }
    const EMPTY: &str = "i64.const 8589934592";
    #[test]
    fn rejects_imports_and_bad_ranges() {
        let bytes = guest(r#"(import "host" "logging" (func))"#, EMPTY, "i64.const 0");
        assert!(Runtime::load(&bytes).is_err());
        let bytes = guest("", "i64.const 8589999999", "i64.const 0");
        assert!(Runtime::load(&bytes).is_err());
        let bytes = guest("", EMPTY, "i64.const 4294967296");
        let (mut runtime, _) = Runtime::load(&bytes).unwrap();
        assert!(runtime.spans("txt", "a", &mut vec![]).is_err());
    }
    #[test]
    fn invalid_utf8_boundaries_and_traps_are_errors() {
        let bytes = guest(
            "",
            EMPTY,
            "i32.const 12 i32.const 1 i32.store
            i32.const 16 i32.const 3 i32.store
            i64.const 51539607560",
        );
        let (mut runtime, _) = Runtime::load(&bytes).unwrap();
        let mut spans = vec![];
        runtime.spans("txt", "a", &mut spans).unwrap();
        assert_eq!(spans, [(0, 1, 3)]);
        assert!(runtime.spans("txt", "🦀", &mut spans).is_err());
        let (mut stopped, _) = Runtime::load(&guest("", EMPTY, "unreachable")).unwrap();
        assert!(stopped.spans("txt", "a", &mut vec![]).is_err());
        runtime.spans("txt", "b", &mut vec![]).unwrap();
    }
    #[test]
    fn startup_fuel_is_bounded() {
        let bytes = guest("", "(loop br 0) i64.const 0", "i64.const 0");
        let error = Runtime::load(&bytes).err().unwrap();
        assert!(error.contains("fuel"), "{error}");
    }
}
