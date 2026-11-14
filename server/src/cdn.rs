use sha2::{Digest, Sha256};

const SALT: &str = "aesydreoi8714dfgqw3nyanpksdgnu";

pub fn cdn_relative_path(path: &str) -> Result<String, &'static str> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.contains('?')
        || path.contains('#')
        || path.contains('%')
        || path.chars().any(char::is_control)
    {
        return Err("invalid asset path");
    }

    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err("invalid asset path");
        }
    }

    let (directory, leaf) = path.rsplit_once('/').unwrap_or(("", path));
    let (stem, extension) = leaf
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .unwrap_or((leaf, ""));
    let mut digest = Sha256::digest(format!("{stem}{SALT}").as_bytes());
    for _ in 1..14 {
        digest = Sha256::digest(digest.iter().map(|byte| byte ^ 0x2c).collect::<Vec<_>>());
    }
    let hashed_leaf = if extension.is_empty() {
        format!("{digest:x}")
    } else {
        format!("{digest:x}.{extension}")
    };

    Ok(if directory.is_empty() {
        hashed_leaf
    } else {
        format!("{directory}/{hashed_leaf}")
    })
}
