use std::path::Path;
use std::sync::{Condvar, Mutex};

pub const MIB: usize = 1024 * 1024;

/// Byte estimates for short-lived raster buffers. Only blocking workers take
/// permits. Oversized images run alone rather than at a lower resolution.
#[derive(Default)]
struct WorkingSet {
    bytes: usize,
    jobs: usize,
}

static ACTIVE: Mutex<WorkingSet> = Mutex::new(WorkingSet { bytes: 0, jobs: 0 });
static READY: Condvar = Condvar::new();
const WORK_LIMIT: usize = 88 * MIB;

impl WorkingSet {
    fn fits(&self, bytes: usize) -> bool {
        self.jobs == 0 || (self.jobs < 3 && self.bytes.saturating_add(bytes) <= WORK_LIMIT)
    }
}

pub struct RasterPermit(usize);

impl RasterPermit {
    pub fn for_file(path: &Path, copies: usize) -> Self {
        let size = image::ImageReader::open(path)
            .ok()
            .and_then(|r| r.with_guessed_format().ok())
            .and_then(|r| r.into_dimensions().ok());
        Self::reserve(size.map_or(WORK_LIMIT, |(w, h)| {
            (w as usize).saturating_mul(h as usize).saturating_mul(4).saturating_mul(copies)
        }))
    }

    pub fn reserve(bytes: usize) -> Self {
        let bytes = bytes.clamp(MIB, WORK_LIMIT);
        let active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        let mut active = READY.wait_while(active, |s| !s.fits(bytes)).unwrap_or_else(|e| e.into_inner());
        active.bytes += bytes;
        active.jobs += 1;
        Self(bytes)
    }
}

impl Drop for RasterPermit {
    fn drop(&mut self) {
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        active.bytes -= self.0;
        active.jobs -= 1;
        READY.notify_all();
    }
}

pub fn under_pressure() -> bool {
    ACTIVE.try_lock().is_ok_and(|s| s.bytes >= WORK_LIMIT / 2)
}

/// A soft target across cached rasters, not a limit on the active editor or video.
pub fn cache_target(idle: bool, pressure: bool, viewer: bool, low_ram: bool) -> usize {
    let mib = match (idle, pressure, viewer) {
        (true, _, _) => 6,
        (_, true, _) => 16,
        (_, _, true) => 44,
        _ => 32,
    };
    mib * MIB / if low_ram { 2 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_jobs_serialize_without_rejecting_oversize_sources() {
        assert!(WorkingSet::default().fits(150 * MIB));
        let busy = WorkingSet { bytes: 64 * MIB, jobs: 1 };
        assert!(!busy.fits(32 * MIB));
        assert!(busy.fits(4 * MIB));
        assert!(!WorkingSet { bytes: 3 * MIB, jobs: 3 }.fits(MIB));
    }

    #[test]
    fn budgets_drop_under_pressure_and_on_idle() {
        let work = cache_target(false, false, false, false);
        let busy = cache_target(false, true, true, false);
        let idle = cache_target(true, false, true, false);
        assert!(idle < busy && busy < work);
        assert!(cache_target(false, false, true, false) > work);
        assert!(cache_target(false, false, false, true) < work);
    }
}
