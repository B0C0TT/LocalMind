use serde::Serialize;
use sysinfo::{CpuRefreshKind, Disks, System};
use std::process::Command;

#[derive(Clone, Debug, Serialize)]
pub struct HardwareReport {
    pub cpu_name: String,
    pub logical_cores: usize,
    pub total_ram_gb: f32,
    pub available_ram_gb: f32,
    pub free_disk_gb: f32,
    pub gpu_note: String,
    pub gpu_name: String,
    pub total_vram_gb: Option<f32>,
    pub free_vram_gb: Option<f32>,
}

pub fn inspect() -> HardwareReport {
    // CPU identity and RAM are enough here; enumerating every process at
    // startup wastes time and CPU on the low-end PCs this app targets.
    let mut sys = System::new();
    sys.refresh_cpu_list(CpuRefreshKind::nothing());
    sys.refresh_memory();

    let cpu_name = sys.cpus().first().map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty()).unwrap_or_else(|| "CPU не определён".into());
    let total_ram_gb = sys.total_memory() as f32 / 1024.0_f32.powi(3);
    let available_ram_gb = sys.available_memory() as f32 / 1024.0_f32.powi(3);

    let disks = Disks::new_with_refreshed_list();
    let free_disk_gb = disks.iter()
        .map(|d| d.available_space() as f64)
        .sum::<f64>() as f32 / 1e9;

    // Query both total and currently free VRAM. Free VRAM is more useful than
    // total VRAM when deciding how much of a model can be offloaded.
    let gpu = Command::new("nvidia-smi")
        .args(["--query-gpu=name,memory.total,memory.free", "--format=csv,noheader,nounits"])
        .output().ok().filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.lines().next().map(str::to_owned));

    let (gpu_name, total_vram_gb, free_vram_gb) = gpu.map(|line| {
        let mut p = line.split(',');
        let name = p.next().unwrap_or("").trim().to_string();
        let total = p.next().and_then(|v| v.trim().parse::<f32>().ok()).map(|m| m / 1024.0);
        let free = p.next().and_then(|v| v.trim().parse::<f32>().ok()).map(|m| m / 1024.0);
        (name, total, free)
    }).unwrap_or_else(|| ("GPU не определена через nvidia-smi".into(), None, None));

    let gpu_note = match (total_vram_gb, free_vram_gb) {
        (Some(total), Some(free)) => format!("{} • VRAM {:.1} GB всего, {:.1} GB свободно", gpu_name, total, free),
        (Some(total), None) => format!("{} • VRAM {:.1} GB всего; свободная память неизвестна", gpu_name, total),
        _ => format!("{} • используется CPU-режим или другой GPU backend", gpu_name),
    };

    HardwareReport {
        cpu_name,
        logical_cores: sys.cpus().len(),
        total_ram_gb,
        available_ram_gb,
        free_disk_gb,
        gpu_note,
        gpu_name,
        total_vram_gb,
        free_vram_gb,
    }
}
