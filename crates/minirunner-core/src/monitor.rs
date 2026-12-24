//! Resource samples and the hysteresis scaler that prevents pause/resume flapping.

use serde::Serialize;
use sysinfo::System;

use crate::config::{Config, MemPressurePause};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PressureLevel {
    Normal = 0,
    Warn = 1,
    Critical = 2,
}

impl PressureLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Warn => "warn",
            Self::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    Cpu,
    Memory,
    DiskFloor,
    Manual,
    Access,
    Drain,
}

impl PauseReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::DiskFloor => "disk_floor",
            Self::Manual => "manual",
            Self::Access => "github_access",
            Self::Drain => "drain",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sample {
    pub cpu_percent: f32,
    pub mem_pressure: PressureLevel,
    pub mem_used_percent: f32,
    /// Memory macOS can still give to new work, after the OS and other apps.
    pub available_memory_gb: f64,
    pub disk_free_gb: f64,
    pub disk_total_gb: f64,
    pub user_active: bool,
    pub at_unix: u64,
}

impl Sample {
    pub fn healthy(at_unix: u64) -> Self {
        Self {
            cpu_percent: 12.0,
            mem_pressure: PressureLevel::Normal,
            mem_used_percent: 35.0,
            available_memory_gb: 64.0,
            disk_free_gb: 80.0,
            disk_total_gb: 256.0,
            user_active: false,
            at_unix,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScaleDirective {
    Allow { max_concurrent: u32 },
    Pause { reason: PauseReason },
    HardStop { reason: PauseReason },
}

impl ScaleDirective {
    pub fn accept_jobs(&self) -> bool {
        matches!(self, Self::Allow { .. })
    }

    pub fn max_concurrent(&self) -> u32 {
        match self {
            Self::Allow { max_concurrent } => *max_concurrent,
            Self::Pause { .. } | Self::HardStop { .. } => 0,
        }
    }

    pub fn reason(&self) -> Option<PauseReason> {
        match self {
            Self::Allow { .. } => None,
            Self::Pause { reason } | Self::HardStop { reason } => Some(*reason),
        }
    }
}

#[derive(Debug, Clone)]
pub struct HysteresisController {
    cpu_pause_percent: f32,
    mem_pause_at: PressureLevel,
    disk_hard_floor_gb: f64,
    pause_when_user_active: bool,
    cooldown_samples: u32,
    configured_max: u32,
    fixed_runners: bool,
    over_streak: u32,
    under_streak: u32,
    paused: bool,
    last_reason: Option<PauseReason>,
}

impl HysteresisController {
    pub fn from_config(config: &Config) -> Self {
        let mut controller = Self {
            cpu_pause_percent: 80.0,
            mem_pause_at: PressureLevel::Warn,
            disk_hard_floor_gb: 12.0,
            pause_when_user_active: false,
            cooldown_samples: 3,
            configured_max: 1,
            fixed_runners: false,
            over_streak: 0,
            under_streak: 0,
            paused: false,
            last_reason: None,
        };
        controller.apply_config(config);
        controller
    }

    pub fn apply_config(&mut self, config: &Config) {
        self.cpu_pause_percent = config.scaling.cpu_pause_percent as f32;
        self.mem_pause_at = match config.scaling.mem_pressure_pause {
            MemPressurePause::Warn => PressureLevel::Warn,
            MemPressurePause::Critical => PressureLevel::Critical,
        };
        self.disk_hard_floor_gb = config.cache.disk_hard_floor_gb as f64;
        self.pause_when_user_active = config.scaling.pause_when_user_active;
        self.cooldown_samples = config.scaling.cooldown_samples.max(1);
        self.configured_max = config.runners.max_concurrent;
        self.fixed_runners = config.is_fixed();
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn observe(&mut self, sample: &Sample) -> ScaleDirective {
        if sample.disk_free_gb < self.disk_hard_floor_gb {
            self.paused = true;
            self.over_streak = self.cooldown_samples;
            self.under_streak = 0;
            self.last_reason = Some(PauseReason::DiskFloor);
            return ScaleDirective::HardStop {
                reason: PauseReason::DiskFloor,
            };
        }

        if let Some(reason) = self.pressure_reason(sample) {
            self.over_streak = self.over_streak.saturating_add(1);
            self.under_streak = 0;
            self.last_reason = Some(reason);
            if !self.paused && self.over_streak >= self.cooldown_samples {
                self.paused = true;
            }
        } else {
            self.under_streak = self.under_streak.saturating_add(1);
            self.over_streak = 0;
            if self.paused && self.under_streak >= self.cooldown_samples {
                self.paused = false;
                self.last_reason = None;
            }
        }

        if self.paused {
            return ScaleDirective::Pause {
                reason: self.last_reason.unwrap_or(PauseReason::Cpu),
            };
        }

        // Scale down before the sustained-pressure pause. Keep one slot during
        // transient spikes so a single sample cannot stop the entire idle pool.
        let headroom = (1.0 - sample.cpu_percent / self.cpu_pause_percent).clamp(0.0, 1.0);
        let slots = self.configured_max as f32;
        let capacity = if self.fixed_runners {
            // The original two-listener setup sheds its first slot halfway to
            // the CPU pause threshold. Keep that point for larger fixed fleets:
            // otherwise even 10% CPU can repeatedly retire an idle runner of eight.
            (slots - 1.) * (2. * headroom)
        } else {
            slots * headroom
        };
        let mut max_concurrent = (capacity.ceil() as u32).min(self.configured_max).max(1);
        if self.pause_when_user_active && sample.user_active {
            max_concurrent = max_concurrent.min(1);
        }
        ScaleDirective::Allow { max_concurrent }
    }

    fn pressure_reason(&self, sample: &Sample) -> Option<PauseReason> {
        let cpu = sample.cpu_percent >= self.cpu_pause_percent;
        let memory = sample.mem_pressure >= self.mem_pause_at;
        match (cpu, memory) {
            (false, false) => None,
            (true, _) => Some(PauseReason::Cpu),
            (false, true) => Some(PauseReason::Memory),
        }
    }
}

pub fn parse_memory_pressure(output: &str) -> Option<PressureLevel> {
    let lower = output.to_ascii_lowercase();
    if lower.contains("critical") {
        return Some(PressureLevel::Critical);
    }
    if lower.contains("warn") {
        return Some(PressureLevel::Warn);
    }
    if lower.contains("normal") {
        return Some(PressureLevel::Normal);
    }
    parse_free_percentage(&lower).map(pressure_from_free_percent)
}

pub fn parse_vm_stat(output: &str) -> Option<PressureLevel> {
    let mut pages = 0.0;
    let mut freeish = 0.0;
    for line in output.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        if !name.starts_with("pages ") {
            continue;
        }
        let digits: String = value.chars().filter(|ch| ch.is_ascii_digit()).collect();
        let count: f64 = digits.parse().ok()?;
        pages += count;
        if name.contains("free") || name.contains("speculative") {
            freeish += count;
        }
    }
    if pages <= 0.0 {
        return None;
    }
    Some(pressure_from_free_percent(freeish / pages * 100.0))
}

pub fn parse_hid_idle_nanos(output: &str) -> Option<u64> {
    for line in output.lines() {
        if line.to_ascii_lowercase().contains("hididletime") {
            let digits: String = line.chars().filter(|ch| ch.is_ascii_digit()).collect();
            if digits.is_empty() {
                return None;
            }
            return digits.parse().ok();
        }
    }
    None
}

pub fn user_is_active(idle_nanos: u64, active_below_secs: u64) -> bool {
    idle_nanos < active_below_secs.saturating_mul(1_000_000_000)
}

pub fn pressure_from_free_percent(free_pct: f64) -> PressureLevel {
    if free_pct < 10.0 {
        PressureLevel::Critical
    } else if free_pct < 25.0 {
        PressureLevel::Warn
    } else {
        PressureLevel::Normal
    }
}

pub fn pressure_from_used_percent(used_pct: f32) -> PressureLevel {
    if used_pct >= 90.0 {
        PressureLevel::Critical
    } else if used_pct >= 75.0 {
        PressureLevel::Warn
    } else {
        PressureLevel::Normal
    }
}

fn parse_free_percentage(lower: &str) -> Option<f64> {
    let marker = "free percentage:";
    let start = lower.find(marker)?;
    let rest = lower[start + marker.len()..].trim();
    let number: String = rest
        .chars()
        .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
        .collect();
    number.parse().ok()
}

const GIB: f64 = 1_073_741_824.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryReading {
    pub total_gb: f64,
    /// Free and reclaimable memory. This already excludes what the OS and other apps hold.
    pub available_gb: f64,
}

pub fn memory_reading() -> MemoryReading {
    let mut system = System::new();
    system.refresh_memory();
    let total_gb = system.total_memory() as f64 / GIB;
    MemoryReading {
        total_gb,
        available_gb: measured_available_gb(&system, total_gb),
    }
}

/// Memory a new worker can still take. On macOS this follows `memory_pressure`,
/// because sysinfo reports 0 available once the compressor holds more pages than
/// the free and inactive queues.
fn measured_available_gb(system: &System, total_gb: f64) -> f64 {
    #[cfg(target_os = "macos")]
    {
        if let Some(output) = command_output("memory_pressure", &["-Q"]) {
            if let Some(percent) = parse_free_percentage(&output.to_ascii_lowercase()) {
                return (total_gb * percent / 100.0).max(0.0);
            }
        }
        if let Some(output) = command_output("vm_stat", &[]) {
            if let Some(gb) = vm_stat_available_gb(&output) {
                return gb;
            }
        }
    }
    let reported = system.available_memory() as f64 / GIB;
    if reported > 0.0 {
        reported
    } else {
        (total_gb - system.used_memory() as f64 / GIB).max(0.0)
    }
}

fn vm_stat_available_gb(output: &str) -> Option<f64> {
    let mut page_size = 4096.0;
    if let Some(start) = output.find("page size of ") {
        let digits: String = output[start + "page size of ".len()..]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        if let Ok(size) = digits.parse::<f64>() {
            page_size = size;
        }
    }
    let mut pages = 0.0;
    let mut found = false;
    for line in output.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "pages free" | "pages inactive" | "pages speculative" | "pages purgeable"
        ) {
            let digits: String = value.chars().filter(|ch| ch.is_ascii_digit()).collect();
            pages += digits.parse::<f64>().ok()?;
            found = true;
        }
    }
    found.then_some(pages * page_size / GIB)
}

pub fn total_memory_gb() -> f64 {
    memory_reading().total_gb
}

pub fn available_memory_gb() -> f64 {
    memory_reading().available_gb
}

pub fn disk_usage_gb(path: &std::path::Path) -> Option<(f64, f64)> {
    let mut cursor = if path.as_os_str().is_empty() {
        std::path::PathBuf::from("/")
    } else {
        path.to_path_buf()
    };
    loop {
        if cursor.exists() {
            if let Ok(stat) = nix::sys::statvfs::statvfs(&cursor) {
                let bsize = stat.fragment_size() as f64;
                let free = stat.blocks_available() as f64 * bsize / 1_073_741_824.0;
                let total = stat.blocks() as f64 * bsize / 1_073_741_824.0;
                return Some((free, total));
            }
        }
        if !cursor.pop() {
            break;
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

pub fn sample_user_active() -> bool {
    #[cfg(target_os = "macos")]
    {
        if let Some(output) = command_output("ioreg", &["-c", "IOHIDSystem"]) {
            if let Some(idle) = parse_hid_idle_nanos(&output) {
                return user_is_active(idle, 60);
            }
        }
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub fn sample_memory_pressure(mem_used_percent: f32) -> PressureLevel {
    #[cfg(target_os = "macos")]
    {
        if let Some(output) = command_output("memory_pressure", &["-Q"]) {
            if let Some(level) = parse_memory_pressure(&output) {
                return level;
            }
        }
        if let Some(output) = command_output("vm_stat", &[]) {
            if let Some(level) = parse_vm_stat(&output) {
                return level;
            }
        }
        pressure_from_used_percent(mem_used_percent)
    }
    #[cfg(not(target_os = "macos"))]
    {
        pressure_from_used_percent(mem_used_percent)
    }
}

/// Live probe. The first CPU reading waits one `sysinfo` interval so the value is a real delta.
pub struct LiveProbe {
    system: System,
    disk_path: std::path::PathBuf,
    primed_cpu: bool,
}

impl LiveProbe {
    pub fn new(disk_path: impl Into<std::path::PathBuf>) -> Self {
        let mut system = System::new();
        system.refresh_memory();
        system.refresh_cpu_usage();
        Self {
            system,
            disk_path: disk_path.into(),
            primed_cpu: false,
        }
    }

    pub fn sample(&mut self, now: u64) -> Sample {
        self.system.refresh_memory();
        if !self.primed_cpu {
            self.system.refresh_cpu_usage();
            std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
            self.primed_cpu = true;
        }
        self.system.refresh_cpu_usage();
        let total = self.system.total_memory();
        let used = self.system.used_memory();
        let mem_used_percent = if total == 0 {
            0.0
        } else {
            (used as f64 / total as f64 * 100.0) as f32
        };
        let total_gb = total as f64 / GIB;
        let available_memory_gb = measured_available_gb(&self.system, total_gb);
        let (disk_free_gb, disk_total_gb) = disk_usage_gb(&self.disk_path).unwrap_or((0.0, 0.0));
        Sample {
            cpu_percent: self.system.global_cpu_usage(),
            mem_pressure: sample_memory_pressure(mem_used_percent),
            mem_used_percent,
            available_memory_gb,
            disk_free_gb,
            disk_total_gb,
            user_active: sample_user_active(),
            at_unix: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn controller() -> HysteresisController {
        HysteresisController::from_config(&Config::default())
    }

    fn hot(cpu: f32, pressure: PressureLevel) -> Sample {
        Sample {
            cpu_percent: cpu,
            mem_pressure: pressure,
            ..Sample::healthy(0)
        }
    }

    #[test]
    fn pauses_and_resumes_only_after_three_consecutive_samples() {
        let mut scaler = controller();
        assert!(scaler
            .observe(&hot(90.0, PressureLevel::Normal))
            .accept_jobs());
        assert!(scaler
            .observe(&hot(91.0, PressureLevel::Normal))
            .accept_jobs());
        let paused = scaler.observe(&hot(80.0, PressureLevel::Normal));
        assert_eq!(
            paused,
            ScaleDirective::Pause {
                reason: PauseReason::Cpu
            }
        );

        assert!(!scaler.observe(&Sample::healthy(1)).accept_jobs());
        assert!(!scaler.observe(&Sample::healthy(2)).accept_jobs());
        assert!(scaler.observe(&Sample::healthy(3)).accept_jobs());
    }

    #[test]
    fn cpu_headroom_scales_both_ways_under_the_ceiling() {
        let mut scaler = controller();
        scaler.configured_max = 4;
        for (cpu, cap) in [(10., 4), (30., 3), (50., 2), (70., 1), (10., 4)] {
            assert_eq!(
                scaler
                    .observe(&hot(cpu, PressureLevel::Normal))
                    .max_concurrent(),
                cap
            );
        }
    }

    #[test]
    fn fixed_capacity_is_stable_at_low_load_and_still_sheds_slots_under_pressure() {
        let mut scaler = controller();
        for count in 1..=crate::config::MAX_RUNNERS {
            scaler.apply_config(&crate::fixed::test_config_with_count(count));
            for cpu in [0., 12., 24., 39., 18.] {
                assert_eq!(
                    scaler
                        .observe(&hot(cpu, PressureLevel::Normal))
                        .max_concurrent(),
                    count
                );
            }
            assert_eq!(
                scaler
                    .observe(&hot(40., PressureLevel::Normal))
                    .max_concurrent(),
                count.saturating_sub(1).max(1)
            );
        }
        for (cpu, cap) in [
            (60., 4),
            (70., 2),
            (85., 1),
            (85., 1),
            (85., 0),
            (10., 0),
            (10., 0),
            (10., 8),
        ] {
            assert_eq!(
                scaler
                    .observe(&hot(cpu, PressureLevel::Normal))
                    .max_concurrent(),
                cap
            );
        }
        let mut automatic = Config::default();
        automatic.runners.max_concurrent = 8;
        scaler.apply_config(&automatic);
        assert_eq!(
            scaler
                .observe(&hot(30., PressureLevel::Normal))
                .max_concurrent(),
            5
        );
    }

    #[test]
    fn alternating_samples_do_not_flap() {
        let mut scaler = controller();
        let pattern = [true, true, false, true, true, false, true, true];
        for hot_sample in pattern {
            let sample = if hot_sample {
                hot(95.0, PressureLevel::Normal)
            } else {
                Sample::healthy(0)
            };
            assert!(
                scaler.observe(&sample).accept_jobs(),
                "flapping sample paused the fleet"
            );
        }
    }

    #[test]
    fn disk_floor_stops_immediately_and_memory_threshold_is_configurable() {
        let mut scaler = controller();
        let mut low_disk = Sample::healthy(0);
        low_disk.disk_free_gb = 11.9;
        assert_eq!(
            scaler.observe(&low_disk),
            ScaleDirective::HardStop {
                reason: PauseReason::DiskFloor
            }
        );

        let mut critical_only = controller();
        critical_only.mem_pause_at = PressureLevel::Critical;
        assert!(critical_only
            .observe(&hot(10.0, PressureLevel::Warn))
            .accept_jobs());
        assert!(critical_only
            .observe(&hot(10.0, PressureLevel::Warn))
            .accept_jobs());
        assert!(critical_only
            .observe(&hot(10.0, PressureLevel::Warn))
            .accept_jobs());

        let mut warn = controller();
        assert!(warn.observe(&hot(10.0, PressureLevel::Warn)).accept_jobs());
        assert!(warn.observe(&hot(10.0, PressureLevel::Warn)).accept_jobs());
        assert_eq!(
            warn.observe(&hot(10.0, PressureLevel::Critical)),
            ScaleDirective::Pause {
                reason: PauseReason::Memory
            }
        );
    }

    #[test]
    fn user_active_caps_concurrency_without_pausing() {
        let mut scaler = controller();
        scaler.pause_when_user_active = true;
        scaler.configured_max = 2;
        let mut active = Sample::healthy(0);
        active.user_active = true;
        assert_eq!(
            scaler.observe(&active),
            ScaleDirective::Allow { max_concurrent: 1 }
        );
        active.user_active = false;
        assert_eq!(
            scaler.observe(&active),
            ScaleDirective::Allow { max_concurrent: 2 }
        );
    }

    #[test]
    fn parses_macos_pressure_vm_stat_and_hid_idle() {
        assert_eq!(
            parse_memory_pressure("The system is currently in a warn memory pressure state."),
            Some(PressureLevel::Warn)
        );
        assert_eq!(
            parse_memory_pressure("System-wide memory free percentage: 8%"),
            Some(PressureLevel::Critical)
        );
        let vm = "\
Mach Virtual Memory Statistics: (page size of 16384 bytes)
Pages free:                               100.
Pages active:                            1000.
Pages inactive:                           200.
Pages speculative:                         50.
Pages wired down:                         400.
Pages occupied by compressor:             250.
";
        assert_eq!(parse_vm_stat(vm), Some(PressureLevel::Critical));
        let available = vm_stat_available_gb(
            "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: 100.\nPages inactive: 200.\nPages speculative: 10.\nPages purgeable: 5.\nPages occupied by compressor: 9000.\n",
        )
        .unwrap();
        assert!((available - 315.0 * 16384.0 / 1_073_741_824.0).abs() < 0.0001);
        let ioreg = "\"HIDIdleTime\" = 5000000000";
        let idle = parse_hid_idle_nanos(ioreg).unwrap();
        assert!(user_is_active(idle, 60));
        assert!(!user_is_active(120_000_000_000, 60));
    }

    #[test]
    fn statvfs_reports_disk_on_this_host() {
        let (free, total) = disk_usage_gb(std::path::Path::new("/")).expect("statvfs /");
        assert!(total > 0.0);
        assert!(free <= total);
    }
}
