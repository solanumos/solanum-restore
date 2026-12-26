pub mod accounts;
pub mod around;
pub mod compare;
pub mod kernel;
pub mod label;
pub mod later;
pub mod layout;
pub mod list;
pub mod menu;
pub mod old;
pub mod swap;
pub mod top;

pub const LONGEST: usize = 6;

pub fn number(text: &str) -> Option<u32> {
    let digits =
        !text.is_empty() && text.len() <= LONGEST && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits || text.starts_with('0') {
        return None;
    }
    text.parse().ok()
}

pub fn root() -> bool {
    unsafe { libc::geteuid() == 0 }
}
