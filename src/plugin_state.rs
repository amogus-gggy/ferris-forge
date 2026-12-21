//! Shared by the installer and the desktop loader. Approval follows the exact
//! module bytes, so replacing an enabled file cannot inherit tool permissions.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grants {
    pub server: bool,
    pub commands: bool,
    pub git: bool,
}
pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
