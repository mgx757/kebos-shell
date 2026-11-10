//! `GpuSampler` on Windows: PDH counters and DXGI adapters. See `crate::gpu`.
use crate::gpu::{aggregate_engines, aggregate_memory, luid_key, pick, Adapter, GpuUsage};
use crate::platform::GpuSampler;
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
        PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, std::ptr::null_mut())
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

impl GpuSampler for PdhSampler {
    /// One reading, or `None` while the counters are unavailable.
    fn sample(&mut self) -> Option<GpuUsage> {
        let started = Instant::now();
        let usage = self.read();
        self.track_cost(started.elapsed());
        usage
    }
}

/// Lives on the 1 s system sampler's thread.
pub struct PdhSampler {
    query: Option<Query>,
    adapters: HashMap<String, Adapter>,
    expanded_at: Instant,
    buffer: Vec<u64>,
    /// Set once the counters are known to be missing; logged once.
    unavailable: bool,
    cost: Duration,
    samples: u32,
}

impl PdhSampler {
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
