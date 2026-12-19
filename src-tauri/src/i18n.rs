use std::path::PathBuf;

use minirunner_core::config::default_config_path;

pub fn locale_path() -> PathBuf {
    default_config_path()
        .parent()
        .map(|dir| dir.join("locale"))
        .unwrap_or_else(|| PathBuf::from("locale"))
}

pub fn known_locale(raw: &str) -> Option<&'static str> {
    let lower = raw.trim().to_ascii_lowercase();
    let code = lower.split(['-', '_', '.']).next().unwrap_or("");
    match code {
        "en" => Some("en"),
        "ko" => Some("ko"),
        "zh" => Some("zh"),
        "ja" => Some("ja"),
        "es" => Some("es"),
        _ => None,
    }
}

pub fn load_locale() -> String {
    if let Ok(raw) = std::fs::read_to_string(locale_path()) {
        if let Some(locale) = known_locale(&raw) {
            return locale.to_string();
        }
    }
    detect_system_locale()
}

pub fn detect_system_locale() -> String {
    if let Ok(output) = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(first) = text.split('"').nth(1) {
            if let Some(locale) = known_locale(first) {
                return locale.to_string();
            }
        }
    }
    for key in ["LC_ALL", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            if let Some(locale) = known_locale(&value) {
                return locale.to_string();
            }
        }
    }
    "en".to_string()
}

pub struct TrayCopy {
    pub workers: String,
    pub resources: String,
    pub pause: &'static str,
    pub resume: &'static str,
    pub open: &'static str,
    pub quit: &'static str,
    pub tooltip: String,
}

pub fn tray_copy(locale: &str, title: &str, free: u32, cpu: f32, ram: f32, disk: f64) -> TrayCopy {
    let cpu = cpu.round() as i64;
    let ram = ram.round() as i64;
    let disk = disk.round() as i64;
    match known_locale(locale).unwrap_or("en") {
        "ko" => TrayCopy {
            workers: format!("워커 {title} · 여유 {free}"),
            resources: format!("CPU {cpu}% · 메모리 {ram}% · 디스크 {disk} GB 남음"),
            pause: "일시정지",
            resume: "재개",
            open: "대시보드 열기",
            quit: "종료",
            tooltip: format!("MiniRunner {title} · CPU {cpu}% · 메모리 {ram}% · {disk} GB 남음"),
        },
        "zh" => TrayCopy {
            workers: format!("执行器 {title} · 空闲 {free}"),
            resources: format!("CPU {cpu}% · 内存 {ram}% · 磁盘剩余 {disk} GB"),
            pause: "暂停",
            resume: "继续",
            open: "打开面板",
            quit: "退出",
            tooltip: format!("MiniRunner {title} · CPU {cpu}% · 内存 {ram}% · 剩余 {disk} GB"),
        },
        "ja" => TrayCopy {
            workers: format!("ワーカー {title} · 空き {free}"),
            resources: format!("CPU {cpu}% · メモリ {ram}% · ディスク空き {disk} GB"),
            pause: "一時停止",
            resume: "再開",
            open: "ダッシュボードを開く",
            quit: "終了",
            tooltip: format!("MiniRunner {title} · CPU {cpu}% · メモリ {ram}% · 空き {disk} GB"),
        },
        "es" => TrayCopy {
            workers: format!("Workers {title} · libres {free}"),
            resources: format!("CPU {cpu}% · RAM {ram}% · {disk} GB libres"),
            pause: "Pausar",
            resume: "Reanudar",
            open: "Abrir panel",
            quit: "Salir",
            tooltip: format!("MiniRunner {title} · CPU {cpu}% · RAM {ram}% · {disk} GB libres"),
        },
        _ => TrayCopy {
            workers: format!("Workers {title} · free {free}"),
            resources: format!("CPU {cpu}% · RAM {ram}% · Disk {disk} GB free"),
            pause: "Pause",
            resume: "Resume",
            open: "Open Dashboard",
            quit: "Quit",
            tooltip: format!("MiniRunner {title} · CPU {cpu}% · RAM {ram}% · {disk} GB free"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_language_tags() {
        assert_eq!(known_locale("ko-KR"), Some("ko"));
        assert_eq!(known_locale("zh_Hans"), Some("zh"));
        assert_eq!(known_locale("ja"), Some("ja"));
        assert_eq!(known_locale("es-MX"), Some("es"));
        assert_eq!(known_locale("fr"), None);
    }

    #[test]
    fn tray_copy_uses_the_selected_language() {
        let copy = tray_copy("ja", "1/2", 1, 12.4, 40.2, 80.6);
        assert!(copy.workers.contains("ワーカー"));
        assert!(copy.workers.contains("1/2"));
        assert_eq!(copy.pause, "一時停止");
        assert!(copy.tooltip.contains("81"));
    }
}
