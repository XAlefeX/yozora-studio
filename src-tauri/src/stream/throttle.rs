//! Decisões puras do streaming: onde guardar o episódio e quanto baixar à frente.

pub const MB: u64 = 1024 * 1024;
/// Teto do modo RAM (spec: ≤ 2,5 GB).
pub const RAM_MAX_BYTES: u64 = 2_560 * MB;
/// O episódio pode usar no máximo esta fração da RAM livre (spec: 35%).
pub const RAM_MAX_FRACTION: f64 = 0.35;
/// Buffer mínimo à frente, em bytes (spec: mín. 64 MB).
pub const MIN_BUFFER_BYTES: f64 = 64.0 * MB as f64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageKind {
    Ram,
    Disk,
}

impl StorageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            StorageKind::Ram => "ram",
            StorageKind::Disk => "disk",
        }
    }
}

/// `mode`: "auto" (padrão), "ram" ou "disk".
pub fn choose_storage(file_size: u64, free_ram: u64, mode: &str) -> StorageKind {
    match mode {
        "ram" => StorageKind::Ram,
        "disk" => StorageKind::Disk,
        _ if file_size > 0
            && file_size <= RAM_MAX_BYTES
            && (file_size as f64) <= RAM_MAX_FRACTION * free_ram as f64 =>
        {
            StorageKind::Ram
        }
        _ => StorageKind::Disk,
    }
}

/// Alvo de buffer à frente em segundos: `minutes`, mas nunca menos que 64 MB de vídeo.
pub fn target_buffer_secs(minutes: u32, bitrate_bps: f64) -> f64 {
    let secs = f64::from(minutes) * 60.0;
    if bitrate_bps > 0.0 { secs.max(MIN_BUFFER_BYTES / bitrate_bps) } else { secs }
}

/// Limite de download (bytes/s) enquanto o buffer à frente já passou do alvo:
/// 1,5× a taxa do vídeo (mínimo 256 KB/s). `None` = sem limite.
pub fn rate_limit_for(buffer_ahead_secs: f64, bitrate_bps: f64, target_secs: f64) -> Option<u32> {
    if bitrate_bps.is_nan() || bitrate_bps <= 0.0 || buffer_ahead_secs < target_secs {
        return None;
    }
    Some((bitrate_bps * 1.5).max(256.0 * 1024.0).min(f64::from(u32::MAX)) as u32)
}

/// RAM física livre agora (bytes). Fora do Windows devolve 0 (força disco).
pub fn free_ram_bytes() -> u64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: estrutura zerada com dwLength preenchido, como a API exige.
        unsafe {
            let mut st: MEMORYSTATUSEX = std::mem::zeroed();
            st.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut st) != 0 {
                return st.ullAvailPhys;
            }
        }
        0
    }
    #[cfg(not(windows))]
    {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_storage_ram_when_fits() {
        assert_eq!(choose_storage(1_400 * MB, 8_000 * MB, "auto"), StorageKind::Ram);
    }

    #[test]
    fn choose_storage_disk_when_large() {
        assert_eq!(choose_storage(3_000 * MB, 32_000 * MB, "auto"), StorageKind::Disk, "acima de 2,5 GB");
        assert_eq!(choose_storage(1_400 * MB, 2_000 * MB, "auto"), StorageKind::Disk, "acima de 35% da RAM livre");
        assert_eq!(choose_storage(100 * MB, 32_000 * MB, "disk"), StorageKind::Disk);
        assert_eq!(choose_storage(9_000 * MB, 1_000 * MB, "ram"), StorageKind::Ram);
    }

    #[test]
    fn rate_limit_throttles_only_above_target() {
        let bitrate = 400_000.0; // ~3,2 Mbit/s
        assert_eq!(rate_limit_for(60.0, bitrate, 180.0), None);
        assert_eq!(rate_limit_for(200.0, bitrate, 180.0), Some(600_000));
        assert_eq!(rate_limit_for(200.0, 50_000.0, 180.0), Some(262_144), "mínimo 256 KB/s");
        assert_eq!(rate_limit_for(999.0, 0.0, 180.0), None, "sem taxa conhecida não limita");
    }

    #[test]
    fn target_buffer_respects_64mb_minimum() {
        assert_eq!(target_buffer_secs(3, 400_000.0), 180.0);
        let low = target_buffer_secs(3, 200_000.0);
        assert!((low - MIN_BUFFER_BYTES / 200_000.0).abs() < 1e-6, "{low}");
    }
}
