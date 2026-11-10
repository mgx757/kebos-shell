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

/// Samples the GPU through the platform layer; `None` when it can't be read.
pub struct GpuSampler(Box<dyn crate::platform::GpuSampler>);

impl GpuSampler {
    pub fn new() -> Self {
        Self(crate::platform::system_stats().gpu_sampler())
    }

    pub fn sample(&mut self) -> Option<GpuUsage> {
        self.0.sample()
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
