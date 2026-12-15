// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 RedRider21
//! Informazioni sul computer che ospita le VM (memoria, processori, schede di
//! rete, dispositivi USB), per i limiti dei cursori e gli elenchi di scelta.

/// Memoria fisica in MB.
pub fn ram_mb() -> u32 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(s) = std::fs::read_to_string("/proc/meminfo") {
            for riga in s.lines() {
                if let Some(v) = riga.strip_prefix("MemTotal:") {
                    let kb: u64 = v.trim().trim_end_matches("kB").trim().parse().unwrap_or(0);
                    if kb > 0 {
                        return (kb / 1024) as u32;
                    }
                }
            }
        }
    }
    #[cfg(windows)]
    {
        if let Some(mb) = ram_mb_windows() {
            return mb;
        }
    }
    16384
}

#[cfg(windows)]
fn ram_mb_windows() -> Option<u32> {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut st: MemoryStatusEx = unsafe { std::mem::zeroed() };
    st.dw_length = std::mem::size_of::<MemoryStatusEx>() as u32;
    // SAFETY: la struttura è inizializzata con la dimensione richiesta dall'API.
    let ok = unsafe { GlobalMemoryStatusEx(&mut st) };
    (ok != 0).then(|| (st.ull_total_phys / (1024 * 1024)) as u32)
}

/// Numero di processori logici.
pub fn cpu() -> u32 {
    std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(2)
}

/// Nomi delle interfacce di rete fisiche (per la scheda con bridge).
pub fn interfacce_rete() -> Vec<String> {
    let mut v = Vec::new();
    #[cfg(target_os = "linux")]
    if let Ok(dir) = std::fs::read_dir("/sys/class/net") {
        for e in dir.flatten() {
            let nome = e.file_name().to_string_lossy().into_owned();
            if nome != "lo" {
                v.push(nome);
            }
        }
    }
    v.sort();
    v
}

/// Dispositivo USB collegato al computer.
#[derive(Clone, Debug)]
pub struct DispositivoUsb {
    pub produttore: String,
    pub prodotto: String,
    pub id_produttore: String,
    pub id_prodotto: String,
}

impl DispositivoUsb {
    pub fn descrizione(&self) -> String {
        let nome = format!("{} {}", self.produttore, self.prodotto).trim().to_string();
        let nome = if nome.is_empty() { "Dispositivo USB".to_string() } else { nome };
        format!("{nome} [{}:{}]", self.id_produttore, self.id_prodotto)
    }
}

pub fn dispositivi_usb() -> Vec<DispositivoUsb> {
    let mut v = Vec::new();
    #[cfg(target_os = "linux")]
    if let Ok(dir) = std::fs::read_dir("/sys/bus/usb/devices") {
        for e in dir.flatten() {
            let p = e.path();
            let leggi = |f: &str| std::fs::read_to_string(p.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
            let id_produttore = leggi("idVendor");
            if id_produttore.is_empty() || leggi("bDeviceClass") == "09" {
                continue; // salta gli hub
            }
            v.push(DispositivoUsb {
                produttore: leggi("manufacturer"),
                prodotto: leggi("product"),
                id_produttore,
                id_prodotto: leggi("idProduct"),
            });
        }
    }
    v
}

#[cfg(test)]
mod test {
    #[test]
    fn valori_sensati() {
        assert!(super::ram_mb() >= 256);
        assert!(super::cpu() >= 1);
    }
}
