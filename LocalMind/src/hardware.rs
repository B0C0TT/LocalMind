use serde::Serialize;
use sysinfo::{Disks, System};

#[derive(Clone, Debug, Serialize)]
pub struct HardwareReport {
    pub cpu_name: String, pub logical_cores: usize,
    pub total_ram_gb: f32, pub free_disk_gb: f32, pub gpu_note: String,
}
pub fn inspect() -> HardwareReport {
    let mut sys=System::new_all(); sys.refresh_all();
    let cpu_name=sys.cpus().first().map(|c|c.brand().to_string())
        .filter(|s|!s.trim().is_empty()).unwrap_or_else(||"CPU не определён".into());
    let total_ram_gb=sys.total_memory() as f32/1024.0/1024.0;
    let disks=Disks::new_with_refreshed_list();
    let free_disk_gb=disks.iter().map(|d|d.available_space() as f64).sum::<f64>() as f32/1e9;
    HardwareReport { cpu_name, logical_cores:sys.cpus().len(), total_ram_gb, free_disk_gb,
        gpu_note:"Определение GPU/VRAM будет добавлено через NVML и DXGI.".into() }
}
