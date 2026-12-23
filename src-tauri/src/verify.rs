//! 安装包校验：下载完拿「摘要」对一遍
//!
//! 摘要统一写成 `算法:十六进制`，比如：
//!   - GitHub Releases API 的 asset.digest → "sha256:abcd…"
//!   - Electron 更新清单（latest.yml）里的 sha512（base64）→ 转成 "sha512:abcd…"
//! 没摘要的来源（比如官网直链）就跳过，不硬校验。

use sha2::{Digest, Sha256, Sha512};
use std::io::Read;
use std::path::Path;

/// 校验一个文件。
/// 返回 (verify, expected, actual)：
///   verify = "ok" | "mismatch" | "none"（没摘要 / 不认识算法）| "error"（读文件出错）
pub fn check(path: &Path, digest: &str) -> (String, String, String) {
    let digest = digest.trim();
    let Some((algo, expected)) = digest.split_once(':') else {
        return ("none".into(), String::new(), String::new());
    };
    let algo = algo.trim().to_lowercase();
    let expected = expected.trim().to_lowercase();
    if expected.is_empty() {
        return ("none".into(), String::new(), String::new());
    }

    let actual = match algo.as_str() {
        "sha256" => hash_file::<Sha256>(path),
        "sha512" => hash_file::<Sha512>(path),
        _ => return ("none".into(), String::new(), String::new()),
    };

    match actual {
        Ok(hex) => {
            if hex.eq_ignore_ascii_case(&expected) {
                ("ok".into(), expected, hex)
            } else {
                ("mismatch".into(), expected, hex)
            }
        }
        Err(e) => ("error".into(), expected, e),
    }
}

/// 流式读文件算哈希（不吃内存），返回小写十六进制
fn hash_file<D: Digest + Default>(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("打开文件失败：{e}"))?;
    let mut hasher = D::new();
    let mut buf = [0u8; 128 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("读文件失败：{e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let out = hasher.finalize();
    Ok(hex(&out))
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// base64 的摘要（electron-builder 的 sha512 是 base64）→ 十六进制
pub fn base64_to_hex(b64: &str) -> Option<String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()?;
    Some(hex(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str, body: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(name);
        std::fs::write(&p, body).unwrap();
        p
    }

    #[test]
    fn sha256_known_vector() {
        let p = tmp("nudge_verify_abc.txt", b"abc");
        let (v, exp, act) = check(
            &p,
            "sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD",
        );
        assert_eq!(v, "ok");
        assert_eq!(exp, act);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn mismatch_no_digest_and_sha512_len() {
        let p = tmp("nudge_verify_abc2.txt", b"abc");
        let (v, _, act) = check(&p, "sha256:0000000000000000000000000000000000000000000000000000000000000000");
        assert_eq!(v, "mismatch");
        assert_eq!(act.len(), 64);

        let (v, _, act) = check(&p, &format!("sha512:{}", "0".repeat(128)));
        assert_eq!(v, "mismatch");
        assert_eq!(act.len(), 128);

        assert_eq!(check(&p, "").0, "none");
        assert_eq!(check(&p, "md5:abcd").0, "none");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn base64_digest_to_hex() {
        // base64("abc") = YWJj → 616263
        assert_eq!(base64_to_hex("YWJj").as_deref(), Some("616263"));
        assert_eq!(base64_to_hex("not base64!!"), None);
    }
}