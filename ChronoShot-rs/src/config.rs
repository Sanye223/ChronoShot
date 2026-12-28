//! 配置读写：%APPDATA%\ChronoShot\ChronoShot.ini。

use std::env;
use std::fs;
use std::path::PathBuf;

use crate::platform;

pub const UNIT_SECONDS: u8 = 0;
pub const UNIT_MINUTES: u8 = 1;
pub const PRESETS: [(i32, u8); 5] = [(10, UNIT_SECONDS), (30, UNIT_SECONDS), (1, UNIT_MINUTES), (5, UNIT_MINUTES), (15, UNIT_MINUTES)];
/// 限时自动停止：可选“小时 / 分钟”两种单位，最长 30 天。
pub const AUTO_STOP_UNIT_HOURS: u8 = 0;
pub const AUTO_STOP_UNIT_MINUTES: u8 = 1;
pub const MAX_AUTO_STOP_HOURS: i32 = 720;
pub const MAX_AUTO_STOP_MINUTES: i32 = 43200;
pub const DEFAULT_AUTO_STOP_VALUE: i32 = 1;

pub fn max_auto_stop_value(unit: u8) -> i32 {
    if unit == AUTO_STOP_UNIT_MINUTES { MAX_AUTO_STOP_MINUTES } else { MAX_AUTO_STOP_HOURS }
}

pub fn auto_stop_to_seconds(value: i32, unit: u8) -> u32 {
    if unit == AUTO_STOP_UNIT_MINUTES { value as u32 * 60 } else { value as u32 * 3600 }
}

pub fn max_value_for_unit(unit: u8) -> i32 {
    if unit == UNIT_MINUTES { 10080 } else { 86400 }
}

pub fn to_seconds(value: i32, unit: u8) -> u32 {
    if unit == UNIT_MINUTES { (value * 60) as u32 } else { value as u32 }
}

pub fn format_clock(total_seconds: f64) -> String {
    let seconds = total_seconds.max(0.0) as u64;
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    if h > 0 {
        format!("{:02}:{:02}:{:02}", h, m, s)
    } else {
        format!("{:02}:{:02}", m, s)
    }
}

pub fn format_interval(seconds: u32) -> String {
    let seconds = seconds.max(1);
    if seconds < 60 {
        return format!("{} 秒", seconds);
    }
    if seconds % 60 == 0 {
        let minutes = seconds / 60;
        if minutes >= 60 && minutes % 60 == 0 {
            return format!("{} 小时", minutes / 60);
        }
        return format!("{} 分钟", minutes);
    }
    format!("{} 分 {} 秒", seconds / 60, seconds % 60)
}

pub fn format_size(num_bytes: u64) -> String {
    if num_bytes >= 1024 * 1024 {
        format!("{:.2} MB", num_bytes as f64 / 1024.0 / 1024.0)
    } else if num_bytes >= 1024 {
        format!("{:.0} KB", num_bytes as f64 / 1024.0)
    } else {
        format!("{} B", num_bytes)
    }
}

/// 按 QSettings 的 INI 规则转义字符串：反斜杠写作 `\\`，双引号写作 `\"`；
/// 含 `;`、`,`、`#` 或首尾空白的值用双引号包裹。这样 Python 版与 Rust 版可以共用同一份配置。
fn escape_ini(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 8);
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    let needs_quotes = value.contains(';')
        || value.contains(',')
        || value.contains('#')
        || value.starts_with(' ')
        || value.ends_with(' ')
        || value.starts_with('\t');
    if needs_quotes {
        format!("\"{}\"", out)
    } else {
        out
    }
}

/// 解析 QSettings 风格转义后的 INI 值（去引号、还原转义字符）。
fn unescape_ini(raw: &str) -> String {
    let trimmed = raw.trim();
    let inner = if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn config_dir() -> PathBuf {
    if let Ok(override_dir) = env::var("CHRONOSHOT_DATA_DIR") {
        if !override_dir.trim().is_empty() {
            return PathBuf::from(override_dir);
        }
    }
    if let Ok(appdata) = env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("ChronoShot");
        }
    }
    PathBuf::from(env::var("USERPROFILE").unwrap_or_else(|_| ".".into())).join(".chronoshot")
}

pub fn default_folder() -> String {
    let base = platform::known_pictures_folder().unwrap_or_else(|| {
        PathBuf::from(env::var("USERPROFILE").unwrap_or_else(|_| ".".into())).join("Pictures")
    });
    base.join("定时截屏").to_string_lossy().to_string()
}

#[derive(Clone, Debug)]
pub struct Config {
    pub interval_value: i32,
    pub interval_unit: u8,
    pub folder: String,
    pub auto_stop_enabled: bool,
    pub auto_stop_value: i32,
    pub auto_stop_unit: u8,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            interval_value: 30,
            interval_unit: UNIT_SECONDS,
            folder: String::new(),
            auto_stop_enabled: false,
            auto_stop_value: DEFAULT_AUTO_STOP_VALUE,
            auto_stop_unit: AUTO_STOP_UNIT_HOURS,
        }
    }
}

impl Config {
    pub fn normalized(mut self) -> Self {
        let unit = if self.interval_unit == UNIT_MINUTES { UNIT_MINUTES } else { UNIT_SECONDS };
        let maxv = max_value_for_unit(unit);
        let value = if (1..=maxv).contains(&self.interval_value) { self.interval_value } else { 30.min(maxv) };
        let folder = self.folder.trim().to_string();
        self.interval_unit = unit;
        self.interval_value = value;
        self.folder = if folder.is_empty() { default_folder() } else { folder };
        let stop_unit = if self.auto_stop_unit == AUTO_STOP_UNIT_MINUTES { AUTO_STOP_UNIT_MINUTES } else { AUTO_STOP_UNIT_HOURS };
        let stop_max = max_auto_stop_value(stop_unit);
        self.auto_stop_unit = stop_unit;
        self.auto_stop_value = self.auto_stop_value.clamp(1, stop_max);
        self
    }

    pub fn interval_seconds(&self) -> u32 {
        to_seconds(self.interval_value, self.interval_unit)
    }

    fn settings_path() -> PathBuf {
        let dir = config_dir();
        let _ = fs::create_dir_all(&dir);
        dir.join("ChronoShot.ini")
    }

    pub fn load() -> Self {
        let path = Self::settings_path();
        let mut cfg = Config::default();
        if let Ok(text) = fs::read_to_string(&path) {
            for raw in text.lines() {
                let line = raw.trim().trim_start_matches('\u{feff}');
                if line.is_empty() || line.starts_with('[') || line.starts_with(';') || line.starts_with('#') {
                    continue;
                }
                if let Some((key, val)) = line.split_once('=') {
                    let key = key.trim();
                    let val = val.trim();
                    match key {
                        "interval_value" => {
                            if let Ok(v) = val.parse::<i32>() {
                                cfg.interval_value = v;
                            }
                        }
                        "interval_unit" => {
                            cfg.interval_unit = if val.parse::<i32>().unwrap_or(0) == 1 { UNIT_MINUTES } else { UNIT_SECONDS };
                        }
                        "folder" => cfg.folder = unescape_ini(val),
                        "auto_stop_enabled" => {
                            cfg.auto_stop_enabled = !val.eq_ignore_ascii_case("false") && val != "0"
                        }
                        "auto_stop_value" => {
                            if let Ok(v) = val.parse::<i32>() {
                                cfg.auto_stop_value = v;
                            }
                        }
                        "auto_stop_unit" => {
                            cfg.auto_stop_unit = if val.parse::<i32>().unwrap_or(0) == 1 {
                                AUTO_STOP_UNIT_MINUTES
                            } else {
                                AUTO_STOP_UNIT_HOURS
                            };
                        }
                        // 兼容先前只支持“小时”的测试版配置。
                        "auto_stop_hours" => {
                            if let Ok(v) = val.parse::<i32>() {
                                cfg.auto_stop_value = v;
                                cfg.auto_stop_unit = AUTO_STOP_UNIT_HOURS;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        cfg.normalized()
    }

    pub fn save(&self) {
        let cfg = self.clone().normalized();
        let path = Self::settings_path();
        let content = format!(
            "[General]\r\ninterval_value={}\r\ninterval_unit={}\r\nfolder={}\r\nauto_stop_enabled={}\r\nauto_stop_value={}\r\nauto_stop_unit={}\r\n",
            cfg.interval_value,
            cfg.interval_unit,
            escape_ini(&cfg.folder),
            if cfg.auto_stop_enabled { "true" } else { "false" },
            cfg.auto_stop_value,
            cfg.auto_stop_unit
        );
        let _ = fs::write(path, content.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 修改 CHRONOSHOT_DATA_DIR 的测试必须串行执行，避免并行测试互相影响。
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn ini_escape_roundtrip() {
        let cases = [
            "E:\\OneDrive\\图片\\定时截屏",
            "C:\\a b\\test;dir#x",
            "C:\\path with space\\子目录",
            "C:\\quote\"dir\\sub",
            "relative/path",
        ];
        for case in cases {
            let encoded = escape_ini(case);
            assert_eq!(unescape_ini(&encoded), case, "encoded={}", encoded);
        }
    }

    #[test]
    fn reads_qsettings_encoded_values() {
        assert_eq!(unescape_ini("E:\\\\OneDrive\\\\图片\\\\定时截屏"), "E:\\OneDrive\\图片\\定时截屏");
        assert_eq!(unescape_ini("\"C:\\\\a b\\\\test;dir#x\""), "C:\\a b\\test;dir#x");
        assert_eq!(unescape_ini("C:\\\\quote\\\"dir\\\\sub"), "C:\\quote\"dir\\sub");
    }

    #[test]
    fn formats_clock_and_interval() {
        assert_eq!(format_clock(30.0), "00:30");
        assert_eq!(format_clock(300.0), "05:00");
        assert_eq!(format_clock(3661.0), "01:01:01");
        assert_eq!(format_interval(30), "30 秒");
        assert_eq!(format_interval(300), "5 分钟");
        assert_eq!(format_interval(90), "1 分 30 秒");
        assert_eq!(format_interval(3600), "1 小时");
        assert_eq!(format_size(1_483_000), "1.41 MB");
    }

    #[test]
    fn auto_stop_config_is_normalized_and_roundtrips() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = Config {
            interval_value: 30,
            interval_unit: UNIT_SECONDS,
            folder: "C:\\shots".to_string(),
            auto_stop_enabled: true,
            auto_stop_value: 8,
            auto_stop_unit: AUTO_STOP_UNIT_HOURS,
        };
        assert_eq!(base.clone().normalized().auto_stop_value, 8);
        assert_eq!(Config { auto_stop_value: 0, ..base.clone() }.normalized().auto_stop_value, 1);
        assert_eq!(Config { auto_stop_value: 9999, ..base.clone() }.normalized().auto_stop_value, 720);
        let minutes = Config { auto_stop_value: 90, auto_stop_unit: AUTO_STOP_UNIT_MINUTES, ..base.clone() }.normalized();
        assert_eq!(minutes.auto_stop_value, 90);
        assert_eq!(minutes.auto_stop_unit, AUTO_STOP_UNIT_MINUTES);
        assert_eq!(auto_stop_to_seconds(minutes.auto_stop_value, minutes.auto_stop_unit), 90 * 60);
        assert_eq!(auto_stop_to_seconds(base.auto_stop_value, base.auto_stop_unit), 8 * 3600);
        assert_eq!(auto_stop_to_seconds(2, AUTO_STOP_UNIT_HOURS), 7200);
        assert_eq!(Config { auto_stop_value: 50000, ..minutes.clone() }.normalized().auto_stop_value, MAX_AUTO_STOP_MINUTES);
        assert!(base.clone().normalized().auto_stop_enabled);
        assert!(!Config::default().auto_stop_enabled);
        assert_eq!(Config::default().auto_stop_value, DEFAULT_AUTO_STOP_VALUE);

        // 保存到独立目录，再读回来确认三个新键都已落盘（分钟单位也往返一致）。
        let dir = std::env::temp_dir().join(format!("chronoshot-cfg-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let old = env::var("CHRONOSHOT_DATA_DIR").ok();
        env::set_var("CHRONOSHOT_DATA_DIR", &dir);
        let mut cfg = minutes.clone();
        cfg.folder = "C:\\snap shots".to_string();
        cfg.save();
        let loaded = Config::load();
        match old {
            Some(v) => env::set_var("CHRONOSHOT_DATA_DIR", v),
            None => env::remove_var("CHRONOSHOT_DATA_DIR"),
        }
        let _ = fs::remove_dir_all(&dir);
        assert!(loaded.auto_stop_enabled);
        assert_eq!(loaded.auto_stop_value, 90);
        assert_eq!(loaded.auto_stop_unit, AUTO_STOP_UNIT_MINUTES);
        assert_eq!(loaded.folder, "C:\\snap shots");
    }

    #[test]
    fn legacy_minimize_on_start_is_ignored_and_not_written_back() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("chronoshot-legacy-cfg-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        fs::write(
            dir.join("ChronoShot.ini"),
            "[General]\r\ninterval_value=45\r\ninterval_unit=0\r\nminimize_on_start=false\r\n",
        )
        .unwrap();
        let old = env::var("CHRONOSHOT_DATA_DIR").ok();
        env::set_var("CHRONOSHOT_DATA_DIR", &dir);
        let loaded = Config::load();
        loaded.save();
        let saved = fs::read_to_string(dir.join("ChronoShot.ini")).unwrap();
        match old {
            Some(v) => env::set_var("CHRONOSHOT_DATA_DIR", v),
            None => env::remove_var("CHRONOSHOT_DATA_DIR"),
        }
        let _ = fs::remove_dir_all(&dir);

        // 旧版关掉过该开关的配置也能正常读取其它键，保存时不再写出废弃键。
        assert_eq!(loaded.interval_value, 45);
        assert!(saved.contains("interval_value=45"));
        assert!(!saved.contains("minimize_on_start"));
    }
}
