//! 自动找源：给「待补来源」的软件猜一个更新源。
//!
//! 三招（按顺序试，前面的更靠谱）：
//!   1. 注册表 `URLUpdateInfo` 字段 —— 有的软件自己就写了（Arke、Mister 都指到 GitHub releases）
//!   2. 安装目录里 Electron 的 `resources\app-update.yml` —— provider: github / generic url + channel
//!   3. GitHub 搜仓库 —— 仓库名要和软件名「对得上」才敢要，标成「猜的」
//!
//! 都没有 → 留给用户手填（待补来源）。

use crate::sources::SourceDef;
use std::path::Path;

/// GitHub 网址 → `owner/repo`
///   https://github.com/Koimsurai/Arke/releases → Koimsurai/Arke
pub fn parse_github_url(u: &str) -> Option<String> {
    let t = u.trim();
    let rest = t
        .strip_prefix("https://")
        .or_else(|| t.strip_prefix("http://"))
        .unwrap_or(t);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);

    let mut it = rest.split('/').filter(|s| !s.is_empty());
    let host = it.next()?.to_ascii_lowercase();
    if host != "github.com" {
        return None;
    }
    let owner = it.next()?;
    let repo = it.next()?.trim_end_matches(".git");
    if owner.is_empty() || repo.is_empty() {
        return None;
    }

    // 排除不是仓库的一级路径
    const NOT_REPO: &[&str] = &[
        "sponsors", "features", "settings", "topics", "orgs", "apps", "marketplace", "login",
        "signup", "about", "pricing", "explore", "notifications", "search", "collections",
    ];
    let low = owner.to_ascii_lowercase();
    if NOT_REPO.contains(&low.as_str()) {
        return None;
    }
    let ok = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if !ok(owner) || !ok(repo) {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

/// 看着像个真网址（有带点的主机名；排除 xxx / example / localhost 这种占位）
fn looks_like_real_url(u: &str) -> bool {
    let Some(rest) = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("").split(':').next().unwrap_or("");
    if host.is_empty() || !host.contains('.') || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    let low = host.to_lowercase();
    !(low.starts_with("xxx") || low.contains("example.") || low == "localhost" || low.starts_with("127."))
}

/// 从注册表里的网址（URLUpdateInfo / URLInfoAbout）猜来源
pub fn from_update_url(u: &str) -> Option<SourceDef> {
    let u = u.trim();
    if u.is_empty() {
        return None;
    }
    if let Some(repo) = parse_github_url(u) {
        return Some(SourceDef::Github { repo });
    }
    let low = u.to_ascii_lowercase();
    if low.ends_with(".yml") || low.ends_with(".yaml") {
        return Some(SourceDef::ElectronFeed { url: u.to_string() });
    }
    if looks_like_real_url(u) {
        return Some(SourceDef::Web { url: u.to_string() });
    }
    None
}

/// 在安装目录里找 Electron 的 app-update.yml 并解析
pub fn from_app_update_yml(location: &str) -> Option<SourceDef> {
    let loc = location.trim().trim_matches('"');
    if loc.is_empty() {
        return None;
    }
    let base = Path::new(loc);
    let cands = [
        base.join("resources").join("app-update.yml"),
        base.join("app-update.yml"),
    ];
    for c in &cands {
        if let Ok(text) = std::fs::read_to_string(c) {
            if let Some(def) = parse_app_update_yml(&text) {
                return Some(def);
            }
        }
    }
    None
}

/// 解析 electron-builder 生成的 app-update.yml（简单的 key: value，够用，不引 yaml 库）
///
/// provider: github  → owner/repo
/// provider: generic → <url>/<channel>.yml（channel 缺省 latest）
pub fn parse_app_update_yml(text: &str) -> Option<SourceDef> {
    let mut provider = String::new();
    let mut owner = String::new();
    let mut repo = String::new();
    let mut url = String::new();
    let mut channel = String::new();

    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with('-') {
            continue;
        }
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim().trim_matches(|c| c == '\'' || c == '"');
        match k {
            "provider" => provider = v.to_string(),
            "owner" => owner = v.to_string(),
            "repo" => repo = v.to_string(),
            "url" => url = v.to_string(),
            "channel" => channel = v.to_string(),
            _ => {}
        }
    }

    if provider.eq_ignore_ascii_case("github") && !owner.is_empty() && !repo.is_empty() {
        return Some(SourceDef::Github {
            repo: format!("{owner}/{repo}"),
        });
    }
    if !url.is_empty() && looks_like_real_url(&url) {
        let base = url.trim_end_matches('/');
        let ch = channel
            .trim()
            .trim_end_matches(".yml")
            .trim_end_matches(".yaml");
        let ch = if ch.is_empty() { "latest" } else { ch };
        return Some(SourceDef::ElectronFeed {
            url: format!("{base}/{ch}.yml"),
        });
    }
    None
}

/// 把软件显示名洗成能拿去 GitHub 搜的词
///   "PixPin 版本 3.7.4.8" → "PixPin"
///   "捣蛋蛙（Croak Squad）" → "捣蛋蛙"
fn clean_query(name: &str) -> Option<String> {
    // 去括号里的内容（中英文括号都算）
    let mut s = String::new();
    let mut depth = 0i32;
    for ch in name.chars() {
        match ch {
            '(' | '（' | '[' | '【' => depth += 1,
            ')' | '）' | ']' | '】' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            _ => {
                if depth == 0 {
                    s.push(ch);
                }
            }
        }
    }
    // 去「版本」「version」和纯版本号的小尾巴
    let kept: Vec<&str> = s
        .split_whitespace()
        .filter(|w| {
            let core = w.trim_matches(|c: char| !c.is_alphanumeric());
            if core.is_empty() || core == "版本" || core.eq_ignore_ascii_case("version") {
                return false;
            }
            let is_ver = core
                .trim_start_matches(['v', 'V'])
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.');
            !is_ver
        })
        .collect();
    let q = kept.join(" ").trim().to_string();
    if q.is_empty() {
        None
    } else {
        Some(q)
    }
}

/// 归一化：只留字母数字（含中文），小写
fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

/// GitHub 搜仓库：仓库名（归一化后）必须和软件名完全一样才认，否则宁可不猜
pub async fn github_search(client: &reqwest::Client, name: &str, gh_token: &str) -> Option<String> {
    let q = clean_query(name)?;
    let want = norm(&q);
    if want.chars().count() < 3 {
        // 太短的词（比如「说吧」）搜出来全是噪音
        return None;
    }

    let mut req = client
        .get("https://api.github.com/search/repositories")
        .header("Accept", "application/vnd.github+json")
        .query(&[("q", format!("{q} in:name")), ("per_page", "10".into())]);
    let tok = gh_token.trim();
    if !tok.is_empty() {
        req = req.header("Authorization", format!("Bearer {tok}"));
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: serde_json::Value = resp.json().await.ok()?;
    let items = v.get("items")?.as_array()?;
    for it in items {
        let full = it.get("full_name").and_then(|x| x.as_str()).unwrap_or("");
        let repo = full.split('/').nth(1).unwrap_or("");
        // 只有名字对得上、还稍微有点人气的仓库才算（0 星的同名小仓库多半是别人随手建的）
        let stars = it.get("stargazers_count").and_then(|x| x.as_u64()).unwrap_or(0);
        if stars >= 10 && norm(repo) == want {
            return Some(full.to_string());
        }
    }
    None
}

/// 系统组件 / 运行库这类不算「要补来源的应用」
pub fn is_noise(name: &str) -> bool {
    let n = name.to_lowercase();
    const KEYS: &[&str] = &[
        "visual c++",
        "redistributable",
        "windows sdk",
        "software development kit",
        "update for ",
        "security update",
        "hotfix",
        "directx",
        ".net framework",
        "vc redist",
        "nvidia",
        "chipset",
        "driver",
        "gameinput",
        "声卡",
    ];
    KEYS.iter().any(|k| n.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_url_variants() {
        assert_eq!(
            parse_github_url("https://github.com/Koimsurai/Arke/releases"),
            Some("Koimsurai/Arke".into())
        );
        assert_eq!(
            parse_github_url("https://github.com/anefzaoui/misterdownloadmanager/releases"),
            Some("anefzaoui/misterdownloadmanager".into())
        );
        assert_eq!(
            parse_github_url("http://www.github.com/a/b.git"),
            Some("a/b".into())
        );
        assert_eq!(parse_github_url("https://github.com/sponsors"), None);
        assert_eq!(parse_github_url("https://pixpin.cn"), None);
    }

    #[test]
    fn update_url_to_source() {
        assert!(matches!(
            from_update_url("https://github.com/Koimsurai/Arke/releases"),
            Some(SourceDef::Github { .. })
        ));
        assert!(matches!(
            from_update_url("https://x.com/foo/latest.yml"),
            Some(SourceDef::ElectronFeed { .. })
        ));
        assert!(matches!(
            from_update_url("https://pixpin.cn"),
            Some(SourceDef::Web { .. })
        ));
        assert!(from_update_url("  ").is_none());
    }

    #[test]
    fn parses_generic_app_update_yml() {
        // 本机 D:\Deepseek\resources\app-update.yml 的真实内容
        let text = r#"provider: generic
url: https://download.deepseek.com/dsh-desk/feeds/win-x64/
channel: stable
updaterCacheDirName: '@deepseek-aidsh-desktop-updater'
publisherName:
  - CN=Hangzhou\20DeepSeek\20Artificial\20Intelligence\20Co.\2c\20Ltd.
"#;
        match parse_app_update_yml(text) {
            Some(SourceDef::ElectronFeed { url }) => {
                assert_eq!(url, "https://download.deepseek.com/dsh-desk/feeds/win-x64/stable.yml")
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn parses_github_app_update_yml() {
        let text = "provider: github\nowner: some-org\nrepo: some-app\nupdaterCacheDirName: x\n";
        match parse_app_update_yml(text) {
            Some(SourceDef::Github { repo }) => assert_eq!(repo, "some-org/some-app"),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn clean_query_strips_version() {
        assert_eq!(clean_query("PixPin 版本 3.7.4.8").as_deref(), Some("PixPin"));
        assert_eq!(clean_query("捣蛋蛙（Croak Squad）").as_deref(), Some("捣蛋蛙"));
        assert_eq!(clean_query("Arke").as_deref(), Some("Arke"));
        assert_eq!(clean_query("v1.2.3").as_deref(), None);
    }

    #[test]
    fn noise_filter() {
        assert!(is_noise("Microsoft Visual C++ 2010  x64 Redistributable - 10.0.40219"));
        assert!(!is_noise("Arke"));
        assert!(!is_noise("DeepSeek Harness"));
    }

    #[test]
    fn rejects_placeholder_urls() {
        // 荣耀超级工作台的 app-update.yml 就是这种占位写法：url: http://xxx/app
        let text = "provider: generic\nurl: http://xxx/app\nchannel: latest\n";
        assert!(parse_app_update_yml(text).is_none());
        assert!(from_update_url("http://xxx/app").is_none());
        assert!(from_update_url("https://www.wps.cn").is_some());
    }
}