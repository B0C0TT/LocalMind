use serde::Serialize;
use std::process::Command;
use sysinfo::{CpuRefreshKind, Disks, System};

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_command: &mut Command) {}

#[derive(Clone, Debug, Serialize)]
pub struct HardwareReport {
    pub cpu_name: String,
    pub logical_cores: usize,
    pub total_ram_gb: f32,
    pub available_ram_gb: f32,
    pub free_disk_gb: f32,
    pub gpu_name: String,
    pub nvidia_smi_available: bool,
    pub total_vram_gb: Option<f32>,
    pub free_vram_gb: Option<f32>,
}

pub fn inspect() -> HardwareReport {
    // CPU identity and RAM are enough here; enumerating every process at
    // startup wastes time and CPU on the low-end PCs this app targets.
    let mut sys = System::new();
    sys.refresh_cpu_list(CpuRefreshKind::nothing());
    sys.refresh_memory();

    let cpu_name = sys.cpus().first()
        .map(|cpu| cpu.brand().trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_default();

    let total_ram_gb = sys.total_memory() as f32 / 1024.0_f32.powi(3);
    let available_ram_gb = sys.available_memory() as f32 / 1024.0_f32.powi(3);

    let disks = Disks::new_with_refreshed_list();
    let free_disk_gb = disks.iter()
        .map(|disk| disk.available_space() as f64)
        .sum::<f64>() as f32 / 1e9;

    // Query both total and currently free VRAM. Free VRAM is more useful than
    // total VRAM when deciding how much of a model can be offloaded.
    let mut gpu_query = Command::new("nvidia-smi");
    gpu_query.args([
        "--query-gpu=name,memory.total,memory.free",
        "--format=csv,noheader,nounits",
    ]);
    hide_console(&mut gpu_query);

    let gpu_line = gpu_query
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|output| output.lines().next().map(str::to_owned));

    let nvidia_smi_available = gpu_line.is_some();
    let (gpu_name, total_vram_gb, free_vram_gb) = gpu_line.map(|line| {
        let mut parts = line.split(',');
        let name = parts.next().unwrap_or("").trim().to_string();
        let total = parts.next()
            .and_then(|value| value.trim().parse::<f32>().ok())
            .map(|mib| mib / 1024.0);
        let free = parts.next()
            .and_then(|value| value.trim().parse::<f32>().ok())
            .map(|mib| mib / 1024.0);
        (name, total, free)
    }).unwrap_or_else(|| (String::new(), None, None));

    HardwareReport {
        cpu_name,
        logical_cores: sys.cpus().len(),
        total_ram_gb,
        available_ram_gb,
        free_disk_gb,
        gpu_name,
        nvidia_smi_available,
        total_vram_gb,
        free_vram_gb,
    }
}
