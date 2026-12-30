use serde::Serialize;
use sysinfo::{Disks, System};
use std::process::Command;

#[derive(Clone, Debug, Serialize)]
pub struct HardwareReport {
    pub cpu_name: String, pub logical_cores: usize,
    pub total_ram_gb: f32, pub free_disk_gb: f32, pub gpu_note: String,
    pub gpu_name: String, pub total_vram_gb: Option<f32>,
}
pub fn inspect() -> HardwareReport {
    let mut sys=System::new_all(); sys.refresh_all();
    let cpu_name=sys.cpus().first().map(|c|c.brand().to_string())
        .filter(|s|!s.trim().is_empty()).unwrap_or_else(||"CPU не определён".into());
    let total_ram_gb=sys.total_memory() as f32/1024.0/1024.0;
    let disks=Disks::new_with_refreshed_list();
    let free_disk_gb=disks.iter().map(|d|d.available_space() as f64).sum::<f64>() as f32/1e9;
    let (gpu_name,total_vram_gb)=Command::new("nvidia-smi")
        .args(["--query-gpu=name,memory.total","--format=csv,noheader,nounits"])
        .output().ok().filter(|o|o.status.success())
        .and_then(|o|String::from_utf8(o.stdout).ok())
        .and_then(|s|s.lines().next().map(str::to_owned))
        .map(|line| { let mut p=line.split(','); let name=p.next().unwrap_or("").trim().to_string();
            let vram=p.next().and_then(|v|v.trim().parse::<f32>().ok()).map(|m|m/1024.0);
            (name,vram) }).unwrap_or_else(||("GPU не определена (NVIDIA)".into(),None));
    let gpu_note=if let Some(v)=total_vram_gb {format!("{} • {:.1} GB VRAM",gpu_name,v)}
        else {format!("{} • VRAM неизвестна; проверка NVIDIA через nvidia-smi",gpu_name)};
    HardwareReport { cpu_name, logical_cores:sys.cpus().len(), total_ram_gb, free_disk_gb,
        gpu_note, gpu_name, total_vram_gb }
}
