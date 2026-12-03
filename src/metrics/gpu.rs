#[derive(Debug, PartialEq, Eq)]
pub struct GpuMemory {
    pub used_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, PartialEq)]
pub struct GpuMetrics {
    pub utilisation: Option<u32>,
    pub memory: Option<GpuMemory>,
    pub temperature: Option<u32>,
    /// Busiest process (pid, SM utilisation %) since the previous sample.
    pub top_process: Option<(u32, f64)>,
}

impl GpuMetrics {
    #[cfg(any(feature = "nvidia", test))]
    fn from_readings(
        utilisation: Option<u32>,
        memory: Option<GpuMemory>,
        temperature: Option<u32>,
    ) -> Option<Self> {
        let utilisation = utilisation.filter(|value| *value <= 100);
        let memory =
            memory.filter(|value| value.total_bytes > 0 && value.used_bytes <= value.total_bytes);
        let temperature = temperature.filter(|value| *value <= 250);
        if utilisation.is_none() && memory.is_none() && temperature.is_none() {
            return None;
        }
        Some(Self {
            utilisation,
            memory,
            temperature,
            top_process: None,
        })
    }
}

pub struct GpuCollector {
    #[cfg(feature = "nvidia")]
    nvml: nvml_wrapper::Nvml,
    #[cfg(feature = "nvidia")]
    uuid: String,
    /// Newest per-process reading seen; the next query covers only newer ones.
    #[cfg(feature = "nvidia")]
    last_seen: u64,
}

#[cfg(feature = "nvidia")]
impl GpuCollector {
    pub fn new() -> Option<Self> {
        // Use the runtime SONAME; the unversioned .so may require a dev package.
        Self::from_library(std::ffi::OsStr::new("libnvidia-ml.so.1"))
    }

    fn from_library(path: &std::ffi::OsStr) -> Option<Self> {
        let nvml = nvml_wrapper::Nvml::builder().lib_path(path).init().ok()?;
        // V1 monitors the first accessible GPU. Retain its UUID so a later
        // sample cannot silently switch to another GPU if indices change.
        let uuid = (0..nvml.device_count().ok()?)
            .find_map(|index| nvml.device_by_index(index).ok()?.uuid().ok())?;
        Some(Self {
            nvml,
            uuid,
            last_seen: 0,
        })
    }

    pub fn sample(&mut self) -> Option<GpuMetrics> {
        use nvml_wrapper::enum_wrappers::device::TemperatureSensor;

        // Retain the NVML instance for repeated sampling; dropping it shuts
        // NVML down. No subprocesses or driver/header dependencies at build time.
        let device = self.nvml.device_by_uuid(self.uuid.as_str()).ok()?;
        let mut metrics = GpuMetrics::from_readings(
            device.utilization_rates().ok().map(|rates| rates.gpu),
            device.memory_info().ok().map(|memory| GpuMemory {
                used_bytes: memory.used,
                total_bytes: memory.total,
            }),
            device.temperature(TemperatureSensor::Gpu).ok(),
        )?;
        // Unsupported or failing per-process stats only mean "unknown process".
        if let Ok(readings) = device.process_utilization_stats(self.last_seen) {
            self.last_seen = readings
                .iter()
                .map(|r| r.timestamp)
                .max()
                .unwrap_or(self.last_seen);
            metrics.top_process = busiest(readings.iter().map(|r| (r.pid, r.sm_util)));
        }
        Some(metrics)
    }
}

/// Average each process's readings over the window; the highest average wins.
/// Processes with no GPU activity or invalid readings are ignored.
#[cfg(any(feature = "nvidia", test))]
fn busiest(readings: impl Iterator<Item = (u32, u32)>) -> Option<(u32, f64)> {
    let mut totals = std::collections::HashMap::<u32, (u64, u64)>::new();
    for (pid, util) in readings.filter(|&(pid, util)| pid > 0 && util <= 100) {
        let (sum, count) = totals.entry(pid).or_default();
        *sum += u64::from(util);
        *count += 1;
    }
    totals
        .into_iter()
        .map(|(pid, (sum, count))| (pid, sum as f64 / count as f64))
        .filter(|&(_, usage)| usage > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
}

#[cfg(not(feature = "nvidia"))]
impl GpuCollector {
    pub fn new() -> Option<Self> {
        None
    }

    pub fn sample(&mut self) -> Option<GpuMetrics> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_valid_readings_in_bytes_percent_and_celsius() {
        let memory = GpuMemory {
            used_bytes: 2 * 1024_u64.pow(3),
            total_bytes: 8 * 1024_u64.pow(3),
        };
        let metrics = GpuMetrics::from_readings(Some(25), Some(memory), Some(44)).unwrap();
        assert_eq!(metrics.utilisation, Some(25));
        assert_eq!(metrics.temperature, Some(44));
        assert_eq!(metrics.memory.unwrap().used_bytes, 2 * 1024_u64.pow(3));
    }

    #[test]
    fn unsupported_metric_does_not_hide_other_readings() {
        let metrics = GpuMetrics::from_readings(
            None,
            Some(GpuMemory {
                used_bytes: 0,
                total_bytes: 8 * 1024_u64.pow(3),
            }),
            Some(44),
        )
        .unwrap();
        assert_eq!(metrics.utilisation, None);
        assert_eq!(metrics.memory.unwrap().used_bytes, 0);
        assert_eq!(metrics.temperature, Some(44));
        let metrics = GpuMetrics::from_readings(Some(0), None, None).unwrap();
        assert_eq!(metrics.utilisation, Some(0));
        assert_eq!(metrics.memory, None);
        assert_eq!(metrics.temperature, None);
    }

    #[test]
    fn entirely_unavailable_gpu_is_omitted() {
        assert_eq!(GpuMetrics::from_readings(None, None, None), None);
    }

    #[test]
    fn rejects_invalid_values_without_fake_defaults() {
        assert_eq!(
            GpuMetrics::from_readings(
                Some(101),
                Some(GpuMemory {
                    used_bytes: 200,
                    total_bytes: 100,
                }),
                Some(u32::MAX)
            ),
            None
        );
        let metrics = GpuMetrics::from_readings(
            Some(100),
            Some(GpuMemory {
                used_bytes: 0,
                total_bytes: 0,
            }),
            None,
        )
        .unwrap();
        assert_eq!(metrics.utilisation, Some(100));
        assert_eq!(metrics.memory, None);
    }

    #[cfg(feature = "nvidia")]
    #[test]
    fn missing_nvml_library_disables_gpu_without_panicking() {
        // /dev/null cannot be a directory; independent of installed hardware.
        assert!(
            GpuCollector::from_library(std::ffi::OsStr::new("/dev/null/lantern-missing-nvml.so"))
                .is_none()
        );
    }

    #[cfg(not(feature = "nvidia"))]
    #[test]
    fn disabled_feature_never_initialises_gpu() {
        assert!(GpuCollector::new().is_none());
    }

    #[test]
    fn busiest_process_has_the_highest_average_and_ignores_idle_or_invalid_readings() {
        let readings = [
            (10, 100),
            (10, 0),
            (20, 60),
            (20, 60),
            (30, 0),
            (0, 90),
            (40, 101),
        ];
        // pid 10 averages 50, pid 20 averages 60; 0, 30 and 40 are ignored.
        assert_eq!(busiest(readings.into_iter()), Some((20, 60.0)));
        assert_eq!(busiest([(30, 0)].into_iter()), None);
        assert_eq!(busiest(std::iter::empty()), None);
    }
}
