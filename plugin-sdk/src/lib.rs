//! Ferris Forge v1. Only C functions, borrowed byte slices and integers cross the ABI.
pub type Emit = unsafe extern "C" fn(*mut (), usize, usize, u32);
pub type Highlight =
    unsafe extern "C" fn(*const u8, usize, *const u8, usize, *mut (), Emit) -> bool;
pub type Manifest = unsafe extern "C" fn() -> *const std::ffi::c_char;

pub const KEYWORD: u32 = 1;
pub const STRING: u32 = 2;
pub const NUMBER: u32 = 3;
pub const COMMENT: u32 = 4;
pub const FUNCTION: u32 = 5;
pub const DECORATOR: u32 = 6;
pub const SYMBOL: u32 = 7;
pub const BRACKET: u32 = 8; // 8..=13

#[macro_export]
macro_rules! export {
    ($json:literal, $highlight:path) => {
        #[no_mangle]
        pub extern "C" fn forge_manifest_v1() -> *const std::ffi::c_char {
            concat!($json, "\0").as_ptr().cast()
        }
        /// # Safety
        /// Host supplies live UTF-8 slices and a synchronous callback for this invocation.
        #[no_mangle]
        pub unsafe extern "C" fn forge_highlight_v1(
            ext: *const u8,
            n: usize,
            src: *const u8,
            len: usize,
            ctx: *mut (),
            emit: $crate::Emit,
        ) -> bool {
            std::panic::catch_unwind(|| {
                let ext =
                    unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(ext, n)) };
                let src =
                    unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(src, len)) };
                $highlight(ext, src, &mut |a, b, c| unsafe { emit(ctx, a, b, c) });
            })
            .is_ok()
        }
    };
}
