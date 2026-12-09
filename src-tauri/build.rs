fn main() {
    // 發佈通路：portable（預設，免安裝單一 exe）或 installed（未來的安裝版）。
    // 安裝版 CI 建置時設 MAIMOTION_DISTRIBUTION=installed；本機預設即 portable。
    let distribution =
        std::env::var("MAIMOTION_DISTRIBUTION").unwrap_or_else(|_| "portable".into());
    let distribution = distribution.trim().to_lowercase();
    let distribution = if distribution == "installed" {
        "installed"
    } else {
        "portable"
    };
    println!("cargo:rustc-env=MAIMOTION_DISTRIBUTION={distribution}");
    oauth_config();
    tauri_build::build();
}

/// 雲端同步的用戶端設定（docs/ACCOUNT_SETUP.md）：環境變數優先（GitHub Actions 從 secrets 帶進來），
/// 沒有就讀 repo 根目錄的 `.local/oauth.env`（不進版控；Windows 版在本機建置用）。
/// 沒有設定時不注入，這份建置就沒有雲端同步（自行編譯的版本）。
fn oauth_config() {
    const KEYS: [&str; 4] = [
        "GOOGLE_CLIENT_ID",
        "GOOGLE_CLIENT_SECRET",
        "DROPBOX_APP_KEY",
        "MICROSOFT_CLIENT_ID",
    ];
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let file = std::path::Path::new(&manifest).join("../.local/oauth.env");
    // 檔案不存在時不登記：登記不存在的檔案會讓每次建置都重跑。之後才建這個檔的話，touch tauri.conf.json 讓它重跑。
    if file.is_file() {
        println!("cargo:rerun-if-changed={}", file.display());
    }
    let text = std::fs::read(&file).ok().map(|bytes| decode_text(&bytes));
    let mut missing = Vec::new();
    for key in KEYS {
        println!("cargo:rerun-if-env-changed={key}");
        let value = std::env::var(key)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .or_else(|| text.as_deref().and_then(|text| env_value(text, key)));
        match value {
            Some(value) => println!("cargo:rustc-env=MAIMOTION_{key}={value}"),
            None => missing.push(key),
        }
    }
    let release = std::env::var("PROFILE").is_ok_and(|profile| profile == "release");
    if release {
        for (prefix, label) in [
            ("GOOGLE_", "Google 雲端硬碟"),
            ("DROPBOX_", "Dropbox"),
            ("MICROSOFT_", "OneDrive"),
        ] {
            if missing.iter().any(|key| key.starts_with(prefix)) {
                println!("cargo:warning=沒有 {label} 的用戶端設定（.local/oauth.env 或環境變數），這份建置的設定頁不會有 {label}");
            }
        }
    }
}

/// 記事本存的是 UTF-8（可能帶 BOM），PowerShell 5.1 的 `>` 存的是 UTF-16 LE，兩種都讀。
fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

/// `KEY=value` 一行一筆；`#` 開頭是註解，值可以加引號。
fn env_value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name.trim() == key).then(|| value.trim().trim_matches('"').trim().to_string())
        })
        .filter(|value| !value.is_empty())
}
