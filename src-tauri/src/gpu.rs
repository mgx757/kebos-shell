//! GPU usage for the status bar, read from the same PDH counters Task Manager
//! uses. Utilisation is `\GPU Engine(*)\Utilization Percentage` summed per
//! engine type, with the busiest engine type as the adapter's value; memory is
//! `\GPU Adapter Memory(*)\Dedicated Usage` against the adapter's dedicated
//! memory from DXGI. The query is opened once and reused; its wildcard
//! instances are re-expanded at most every 10 s, as processes come and go.
//! With several adapters the busiest one is shown and the others are named.
//! When the counters are missing (no GPU, an old Windows, a remote session)
//! the value is hidden and that is logged once.
use serde::Serialize;
use std::collections::HashMap;

/// The adapter shown in the status bar.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuUsage {
    pub name: String,
    /// Percent, 0–100.
    pub utilization: f32,
    pub used_memory: u64,
    pub total_memory: u64,
    /// The names of the other adapters, for the tooltip.
    pub other_adapters: Vec<String>,
}

/// A hardware adapter known to DXGI.
#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub name: String,
    pub dedicated_memory: u64,
}

/// The adapter key of a PDH instance name: its LUID, lower case, such as
/// `0x00000000_0x0000d1a5`. Engine instances look like
/// `pid_1234_luid_0x00000000_0x0000D1A5_phys_0_eng_0_engtype_3D`; adapter
/// memory instances like `luid_0x00000000_0x0000D1A5_phys_0`.
fn adapter_key(instance: &str) -> Option<String> {
    let start = instance.find("luid_")? + "luid_".len();
    let rest = &instance[start..];
    let end = rest.find("_phys").unwrap_or(rest.len());
    let key = &rest[..end];
    (!key.is_empty()).then(|| key.to_ascii_lowercase())
}

/// The engine type of an engine instance, such as `3D` or `Video Decode`.
fn engine_type(instance: &str) -> Option<&str> {
    let start = instance.find("engtype_")? + "engtype_".len();
    Some(&instance[start..]).filter(|kind| !kind.is_empty())
}

/// The key DXGI's LUID gives, in the form `adapter_key` returns.
pub fn luid_key(high: i32, low: u32) -> String {
    format!("0x{:08x}_0x{:08x}", high as u32, low)
}

/// Utilisation per adapter from per-engine samples: each engine type is the
/// sum of its instances, and the adapter's value is its busiest engine type,
/// capped at 100.
pub fn aggregate_engines<'a>(
    samples: impl IntoIterator<Item = (&'a str, f64)>,
) -> HashMap<String, f32> {
    let mut per_type: HashMap<(String, &str), f64> = HashMap::new();
    for (instance, value) in samples {
        let (Some(adapter), Some(kind)) = (adapter_key(instance), engine_type(instance)) else {
            continue;
        };
        if value.is_finite() && value > 0.0 {
            *per_type.entry((adapter, kind)).or_default() += value;
        }
    }
    let mut per_adapter: HashMap<String, f32> = HashMap::new();
    for ((adapter, _), total) in per_type {
        let value = total.min(100.0) as f32;
        let entry = per_adapter.entry(adapter).or_default();
        *entry = entry.max(value);
    }
    per_adapter
}

/// Dedicated memory in use per adapter, summed over its physical parts.
pub fn aggregate_memory<'a>(
    samples: impl IntoIterator<Item = (&'a str, f64)>,
) -> HashMap<String, u64> {
    let mut per_adapter: HashMap<String, u64> = HashMap::new();
    for (instance, value) in samples {
        if let Some(adapter) = adapter_key(instance) {
            if value.is_finite() && value > 0.0 {
                *per_adapter.entry(adapter).or_default() += value as u64;
            }
        }
    }
    per_adapter
}

/// The busiest known adapter, with the others named; `None` without one.
pub fn pick(
    adapters: &HashMap<String, Adapter>,
    utilization: &HashMap<String, f32>,
    memory: &HashMap<String, u64>,
) -> Option<GpuUsage> {
    let mut readings: Vec<GpuUsage> = adapters
        .iter()
        .map(|(key, adapter)| GpuUsage {
            name: adapter.name.clone(),
            utilization: utilization.get(key).copied().unwrap_or(0.0),
            used_memory: memory.get(key).copied().unwrap_or(0),
            total_memory: adapter.dedicated_memory,
            other_adapters: Vec::new(),
        })
        .collect();
    readings.sort_by(|a, b| {
        b.utilization
            .total_cmp(&a.utilization)
            .then(b.used_memory.cmp(&a.used_memory))
            .then(a.name.cmp(&b.name))
    });
    let mut readings = readings.into_iter();
    let mut busiest = readings.next()?;
    busiest.other_adapters = readings.map(|reading| reading.name).collect();
    Some(busiest)
}

#[cfg(windows)]
pub use windows_impl::GpuSampler;

#[cfg(not(windows))]
pub struct GpuSampler;

#[cfg(not(windows))]
impl GpuSampler {
    pub fn new() -> Self {
        Self
    }

    pub fn sample(&mut self) -> Option<GpuUsage> {
        None
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::{aggregate_engines, aggregate_memory, luid_key, pick, Adapter, GpuUsage};
    use std::{
        collections::HashMap,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW, PdhRemoveCounter, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA,
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    };

    const ENGINE_PATH: &str = r"\GPU Engine(*)\Utilization Percentage";
    const MEMORY_PATH: &str = r"\GPU Adapter Memory(*)\Dedicated Usage";
    const EXPAND_INTERVAL: Duration = Duration::from_secs(10);
    /// Formatting with no instance cap: an engine's instances are summed.
    const PDH_FMT_NOCAP100: u32 = 0x0000_8000;

    /// The open PDH query and its two wildcard counters.
    struct Query {
        query: PDH_HQUERY,
        engine: PDH_HCOUNTER,
        memory: PDH_HCOUNTER,
    }

    impl Query {
        fn open() -> Result<Self, u32> {
            let mut query: PDH_HQUERY = std::ptr::null_mut();
            // SAFETY: a null data source is the live system; `query` is written on success.
            let status = unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) };
            if status != 0 {
                return Err(status);
            }
            let mut this = Self {
                query,
                engine: std::ptr::null_mut(),
                memory: std::ptr::null_mut(),
            };
            this.add_counters()?;
            Ok(this)
        }

        fn add_counters(&mut self) -> Result<(), u32> {
            self.engine = add_counter(self.query, ENGINE_PATH)?;
            self.memory = add_counter(self.query, MEMORY_PATH)?;
            Ok(())
        }

        /// Removes and re-adds the counters, which re-expands their wildcard
        /// instances, then takes the baseline the next rate needs.
        fn expand(&mut self) -> Result<(), u32> {
            for counter in [self.engine, self.memory] {
                if !counter.is_null() {
                    // SAFETY: the counter belongs to this open query.
                    unsafe { PdhRemoveCounter(counter) };
                }
            }
            self.engine = std::ptr::null_mut();
            self.memory = std::ptr::null_mut();
            self.add_counters()?;
            self.collect()
        }

        fn collect(&self) -> Result<(), u32> {
            // SAFETY: the query is open for the life of `self`.
            match unsafe { PdhCollectQueryData(self.query) } {
                0 => Ok(()),
                status => Err(status),
            }
        }
    }

    impl Drop for Query {
        fn drop(&mut self) {
            // SAFETY: closing the query also frees its counters.
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    fn add_counter(query: PDH_HQUERY, path: &str) -> Result<PDH_HCOUNTER, u32> {
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let mut counter: PDH_HCOUNTER = std::ptr::null_mut();
        // SAFETY: `wide` is NUL-terminated and outlives the call.
        let status = unsafe { PdhAddEnglishCounterW(query, wide.as_ptr(), 0, &mut counter) };
        if status == 0 {
            Ok(counter)
        } else {
            Err(status)
        }
    }

    /// Every valid instance of a wildcard counter, as (name, value).
    fn read_counter(counter: PDH_HCOUNTER, buffer: &mut Vec<u64>) -> Vec<(String, f64)> {
        let format = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
        let mut size = 0u32;
        let mut count = 0u32;
        // SAFETY: a zero size with a null buffer asks for the size needed.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                counter,
                format,
                &mut size,
                &mut count,
                std::ptr::null_mut(),
            )
        };
        if status != PDH_MORE_DATA || size == 0 {
            return Vec::new();
        }
        // u64 words keep the items, which hold f64s and pointers, aligned.
        let words = (size as usize).div_ceil(std::mem::size_of::<u64>());
        buffer.clear();
        buffer.resize(words, 0);
        let mut size = (words * std::mem::size_of::<u64>()) as u32;
        // SAFETY: the buffer holds `size` bytes, aligned for the item type.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                counter,
                format,
                &mut size,
                &mut count,
                buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
            )
        };
        if status != 0 {
            return Vec::new();
        }
        // SAFETY: on success PDH wrote `count` items at the start of the buffer.
        let items = unsafe {
            std::slice::from_raw_parts(
                buffer.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
                count as usize,
            )
        };
        items
            .iter()
            .filter(|item| {
                matches!(
                    item.FmtValue.CStatus,
                    PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
                ) && !item.szName.is_null()
            })
            .map(|item| {
                // SAFETY: szName is a NUL-terminated string inside the buffer.
                let name = unsafe { wide_str(item.szName) };
                // SAFETY: PDH_FMT_DOUBLE fills the double member.
                let value = unsafe { item.FmtValue.Anonymous.doubleValue };
                (name, value)
            })
            .collect()
    }

    /// # Safety
    /// `text` must point at a NUL-terminated UTF-16 string.
    unsafe fn wide_str(text: *const u16) -> String {
        let mut len = 0;
        // SAFETY: the caller promises a NUL terminator.
        while unsafe { *text.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: the `len` units before the NUL are readable.
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) })
    }

    /// Hardware adapters by LUID key; software adapters are left out.
    fn adapters() -> HashMap<String, Adapter> {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
        };
        let mut found = HashMap::new();
        // SAFETY: plain COM factory creation; failure is handled.
        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
            return found;
        };
        for index in 0.. {
            // SAFETY: enumeration stops at the first error (DXGI_ERROR_NOT_FOUND).
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
                break;
            };
            // SAFETY: the adapter is a live COM object.
            let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let len = desc
                .Description
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len])
                .trim()
                .to_owned();
            found.insert(
                luid_key(desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart),
                Adapter {
                    name,
                    dedicated_memory: desc.DedicatedVideoMemory as u64,
                },
            );
        }
        found
    }

    /// Lives on the 1 s system sampler's thread.
    pub struct GpuSampler {
        query: Option<Query>,
        adapters: HashMap<String, Adapter>,
        expanded_at: Instant,
        buffer: Vec<u64>,
        /// Set once the counters are known to be missing; logged once.
        unavailable: bool,
        cost: Duration,
        samples: u32,
    }

    impl GpuSampler {
        pub fn new() -> Self {
            let mut this = Self {
                query: None,
                adapters: HashMap::new(),
                expanded_at: Instant::now(),
                buffer: Vec::new(),
                unavailable: false,
                cost: Duration::ZERO,
                samples: 0,
            };
            this.adapters = adapters();
            if this.adapters.is_empty() {
                this.disable("no hardware graphics adapter");
                return this;
            }
            match Query::open().and_then(|query| query.collect().map(|()| query)) {
                Ok(query) => this.query = Some(query),
                Err(status) => this.disable(&format!("PDH status {status:#x}")),
            }
            this
        }

        fn disable(&mut self, reason: &str) {
            if !self.unavailable {
                tracing::info!(reason, "GPU counters unavailable; GPU usage hidden");
            }
            self.unavailable = true;
            self.query = None;
        }

        /// One reading, or `None` while the counters are unavailable.
        pub fn sample(&mut self) -> Option<GpuUsage> {
            let started = Instant::now();
            let usage = self.read();
            self.track_cost(started.elapsed());
            usage
        }

        fn read(&mut self) -> Option<GpuUsage> {
            let query = self.query.as_mut()?;
            if let Err(status) = query.collect() {
                self.disable(&format!("PDH collect status {status:#x}"));
                return None;
            }
            let engines = read_counter(query.engine, &mut self.buffer);
            let memory = read_counter(query.memory, &mut self.buffer);
            let utilization = aggregate_engines(engines.iter().map(|(n, v)| (n.as_str(), *v)));
            let memory = aggregate_memory(memory.iter().map(|(n, v)| (n.as_str(), *v)));
            if self.expanded_at.elapsed() >= EXPAND_INTERVAL {
                self.expanded_at = Instant::now();
                if let Err(status) = query.expand() {
                    self.disable(&format!("PDH re-expand status {status:#x}"));
                }
                // A new adapter (a dock, an eGPU) shows up as an unknown LUID.
                if memory.keys().any(|key| !self.adapters.contains_key(key)) {
                    let found = adapters();
                    if !found.is_empty() {
                        self.adapters = found;
                    }
                }
            }
            pick(&self.adapters, &utilization, &memory)
        }

        /// Logs the sampler's average cost once a minute, at debug level.
        fn track_cost(&mut self, elapsed: Duration) {
            self.cost += elapsed;
            self.samples += 1;
            if self.samples >= 60 {
                tracing::debug!(
                    average_ms = self.cost.as_secs_f64() * 1000.0 / f64::from(self.samples),
                    "GPU sampler cost"
                );
                self.cost = Duration::ZERO;
                self.samples = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NVIDIA: &str = "0x00000000_0x0000d1a5";
    const INTEL: &str = "0x00000000_0x0000e2b7";

    fn adapters() -> HashMap<String, Adapter> {
        HashMap::from([
            (
                NVIDIA.to_owned(),
                Adapter {
                    name: "NVIDIA GeForce RTX 4070".to_owned(),
                    dedicated_memory: 12 << 30,
                },
            ),
            (
                INTEL.to_owned(),
                Adapter {
                    name: "Intel(R) UHD Graphics".to_owned(),
                    dedicated_memory: 128 << 20,
                },
            ),
        ])
    }

    #[test]
    fn engines_sum_per_type_and_take_the_busiest_type() {
        let samples = [
            (
                "pid_100_luid_0x00000000_0x0000D1A5_phys_0_eng_0_engtype_3D",
                20.0,
            ),
            (
                "pid_200_luid_0x00000000_0x0000D1A5_phys_0_eng_0_engtype_3D",
                15.5,
            ),
            (
                "pid_200_luid_0x00000000_0x0000D1A5_phys_0_eng_3_engtype_Video Decode",
                30.0,
            ),
            (
                "pid_300_luid_0x00000000_0x0000D1A5_phys_0_eng_5_engtype_Copy",
                4.0,
            ),
            (
                "pid_300_luid_0x00000000_0x0000E2B7_phys_0_eng_0_engtype_3D",
                7.0,
            ),
            (
                "pid_400_luid_0x00000000_0x0000E2B7_phys_0_eng_0_engtype_3D",
                2.0,
            ),
            ("_Total", 99.0),
            (
                "pid_500_luid_0x00000000_0x0000E2B7_phys_0_eng_0_engtype_3D",
                f64::NAN,
            ),
        ];
        let result = aggregate_engines(samples);
        assert_eq!(result.len(), 2);
        assert!((result[NVIDIA] - 35.5).abs() < 1e-4);
        assert!((result[INTEL] - 9.0).abs() < 1e-4);
    }

    #[test]
    fn engine_sums_are_capped_at_100() {
        let samples = [
            (
                "pid_1_luid_0x00000000_0x0000D1A5_phys_0_eng_0_engtype_3D",
                80.0,
            ),
            (
                "pid_2_luid_0x00000000_0x0000D1A5_phys_0_eng_0_engtype_3D",
                60.0,
            ),
        ];
        assert_eq!(aggregate_engines(samples)[NVIDIA], 100.0);
    }

    #[test]
    fn memory_sums_physical_parts() {
        let samples = [
            ("luid_0x00000000_0x0000D1A5_phys_0", 1_000.0),
            ("luid_0x00000000_0x0000D1A5_phys_1", 500.0),
            ("luid_0x00000000_0x0000E2B7_phys_0", 64.0),
        ];
        let result = aggregate_memory(samples);
        assert_eq!(result[NVIDIA], 1_500);
        assert_eq!(result[INTEL], 64);
    }

    #[test]
    fn the_busiest_adapter_is_shown_and_the_others_named() {
        let utilization = HashMap::from([(NVIDIA.to_owned(), 12.0), (INTEL.to_owned(), 40.0)]);
        let memory = HashMap::from([(NVIDIA.to_owned(), 1_300_000_000)]);
        let Some(usage) = pick(&adapters(), &utilization, &memory) else {
            panic!("an adapter should be picked");
        };
        assert_eq!(usage.name, "Intel(R) UHD Graphics");
        assert_eq!(usage.utilization, 40.0);
        assert_eq!(usage.used_memory, 0);
        assert_eq!(usage.other_adapters, ["NVIDIA GeForce RTX 4070"]);
    }

    #[test]
    fn missing_counters_hide_the_value() {
        let empty = HashMap::new();
        assert_eq!(pick(&HashMap::new(), &empty, &HashMap::new()), None);
        // Known adapters with no counter data read as idle, not as an error.
        let Some(usage) = pick(&adapters(), &empty, &HashMap::new()) else {
            panic!("known adapters still report");
        };
        assert_eq!(usage.utilization, 0.0);
        assert_eq!(usage.other_adapters.len(), 1);
    }

    #[test]
    fn dxgi_luids_match_pdh_instances() {
        assert_eq!(luid_key(0, 0xD1A5), NVIDIA);
        assert_eq!(
            adapter_key("luid_0x00000000_0x0000D1A5_phys_0").as_deref(),
            Some(NVIDIA)
        );
        assert_eq!(adapter_key("_Total"), None);
    }

    #[test]
    fn the_sampler_never_fails() {
        // On machines without counters this is None; either way, no panic.
        let mut sampler = GpuSampler::new();
        let _ = sampler.sample();
        let _ = sampler.sample();
    }

    /// `cargo test --release gpu_sampler_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "measurement; run by hand"]
    fn gpu_sampler_cost() {
        let mut sampler = GpuSampler::new();
        let wall = std::time::Instant::now();
        let mut busy = std::time::Duration::ZERO;
        let mut last = None;
        for _ in 0..15 {
            let started = std::time::Instant::now();
            last = sampler.sample();
            busy += started.elapsed();
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        let share = busy.as_secs_f64() / wall.elapsed().as_secs_f64() * 100.0;
        println!(
            "GPU sampler: {busy:?} busy over 15 samples ({share:.2}% of one core); last {last:?}"
        );
    }
}
