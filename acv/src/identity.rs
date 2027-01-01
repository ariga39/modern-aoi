use sha2::{Digest, Sha256};
pub const ORIGINALS: [&str; 3] = [
    "41b38d51bb25823ab181976190290f396596d28c47bb2afa15486489a4cbaf14",
    "569b6e3fdb445d45d7e3bf420bc85c3a5b8960842cac02db45e678c928bc89a2",
    "dd7c27bde30acb2ee068de672ca8b6593246fa5e4d488b5e39b8a5c13d9a3b4b",
];
pub fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub const EXPORT: &[u8] = b"?PGSVINTERFACE@@YGKHKKKKK@Z";
pub const MARKER: &[u8] = b"modern-aoi/acv/1x/v1";
