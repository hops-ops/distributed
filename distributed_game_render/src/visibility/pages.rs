//! Fixed-size detail pages. Base geometry is always resident. Consumers use
//! the base whenever the detail slot is absent, even on an upload error.

/// A single candidate for detail. Larger priorities win. A camera can add
/// lower-priority requests for a predicted future position to use spare
/// bandwidth after all current requests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageRequest {
    /// Index into the content version used to create the table.
    pub page: usize,
    /// Projected size or error, possibly biased for hysteresis.
    pub priority: f64,
}

/// Work admitted by [`PageTable::prepare`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UploadStats {
    /// Number of pages written.
    pub pages: usize,
    /// Actual bytes of detail uploaded, excluding the draw list.
    pub bytes: usize,
    /// Number of pages kept in memory after admission.
    pub resident: usize,
}

/// Maps a dense set of immutable page IDs to a bounded set of reusable
/// GPU slots. Invalidate affected pages on an edit or replace the table on
/// a new seed, content version or topology. No frame copies or GPU fences
/// are needed when draws and uploads share the same queue in order.
pub struct PageTable {
    bytes: usize,
    slots: Vec<Option<usize>>,
    pages: Vec<Option<usize>>,
    needed: Vec<bool>,
    cursor: usize,
    resident: usize,
}

impl PageTable {
    /// The drawable page count and the physical memory limit are independent.
    /// A page larger than the limit, or a zero page size, disables refinement.
    #[must_use]
    pub fn new(pages: usize, page_bytes: usize, memory_bytes: usize) -> Self {
        let limit = memory_bytes
            .checked_div(page_bytes)
            .unwrap_or_default()
            .min(pages);
        Self {
            bytes: page_bytes,
            slots: vec![None; limit],
            pages: vec![None; pages],
            needed: vec![false; pages],
            cursor: 0,
            resident: 0,
        }
    }

    /// Apply a different residency budget without flushing the retained
    /// prefix. On a downgrade, any page beyond the new end will use its
    /// base until it wins a surviving slot. Keep the backing GPU allocation
    /// large enough for the highest budget.
    pub fn set_memory_limit(&mut self, bytes: usize) {
        let count = bytes
            .checked_div(self.bytes)
            .unwrap_or_default()
            .min(self.pages.len());
        if count < self.slots.len() {
            for page in self.slots.drain(count..).flatten() {
                self.pages[page] = None;
                self.resident -= 1;
            }
            if self.cursor >= count {
                self.cursor = 0;
            }
        } else {
            self.slots.resize(count, None);
        }
    }

    /// Resident slot index. Missing and out-of-version IDs select the base.
    #[must_use]
    pub fn slot(&self, page: usize) -> Option<usize> {
        self.pages.get(page).copied().flatten()
    }

    /// Drop a modified page immediately. A later request calls the uploader
    /// even if the same GPU slot can be used again.
    pub fn invalidate(&mut self, page: usize) {
        if let Some(slot) = self.slot(page) {
            self.slots[slot] = None;
            self.pages[page] = None;
            self.resident -= 1;
            self.cursor = slot;
        }
    }

    /// Admit the highest-priority unique requests up to the resident limit.
    /// Protect resident winners before recycling any other slot. A steady
    /// oversubscribed view therefore stops uploading. The independent byte
    /// limit applies even to the first frame, turns and teleports.
    ///
    /// # Errors
    ///
    /// Propagates a failed upload. A slot is published only after the caller
    /// accepts the data. Partially written slots are never returned by
    /// [`Self::slot`].
    pub fn prepare<E>(
        &mut self,
        requests: &mut [PageRequest],
        upload_bytes: usize,
        mut upload: impl FnMut(usize, usize) -> Result<(), E>,
    ) -> Result<UploadStats, E> {
        let mut stats = UploadStats::default();
        self.needed.fill(false);
        requests
            .sort_unstable_by(|a, b| b.priority.total_cmp(&a.priority).then(a.page.cmp(&b.page)));
        let mut winners = 0;
        for &PageRequest { page, priority } in requests.iter() {
            if winners >= self.slots.len() {
                break;
            }
            if page >= self.pages.len()
                || !priority.is_finite()
                || priority <= 0.
                || self.needed[page]
            {
                continue;
            }
            self.needed[page] = true;
            winners += 1;
        }
        for &PageRequest { page, .. } in requests.iter() {
            if upload_bytes - stats.bytes < self.bytes {
                break;
            }
            if page >= self.pages.len() || !self.needed[page] || self.slot(page).is_some() {
                continue;
            }
            // At most one sweep of the slot array over the whole frame:
            // every inserted slot is a winner and every missing winner
            // guarantees at least one free or unprotected slot.
            while self.slots[self.cursor].is_some_and(|id| self.needed[id]) {
                self.cursor = (self.cursor + 1) % self.slots.len();
            }
            let slot = self.cursor;
            if let Some(old) = self.slots[slot].take() {
                self.pages[old] = None;
                self.resident -= 1;
            }
            upload(slot, page)?;
            self.slots[slot] = Some(page);
            self.pages[page] = Some(slot);
            self.resident += 1;
            self.cursor = (slot + 1) % self.slots.len();
            stats.pages += 1;
            stats.bytes += self.bytes;
        }
        stats.resident = self.resident;
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(page: usize, priority: f64) -> PageRequest {
        PageRequest { page, priority }
    }

    #[test]
    fn uploads_respect_budget_pin_priority_and_converge_under_pressure() {
        let mut table = PageTable::new(9, 10, 29);
        let mut demand = [
            request(3, 1.),
            request(5, 4.),
            request(0, 3.),
            request(5, 2.),
        ];
        let mut memory = [None; 2];
        let mut upload = |slot, page| {
            memory[slot] = Some(page);
            Ok::<_, ()>(())
        };
        for limit in [0, 9, 11, 10, 99, 99] {
            let stats = table.prepare(&mut demand, limit, &mut upload).unwrap();
            assert!(stats.bytes <= limit);
            assert!(stats.resident <= 2);
            assert_eq!(stats.pages, usize::from(matches!(limit, 10 | 11)));
        }
        let five = table.slot(5);
        assert!(five.is_some());
        assert_eq!(table.slot(3), None);
        let changed = table
            .prepare(&mut [request(2, 6.), request(5, 1.)], 12, &mut upload)
            .unwrap();
        assert_eq!(
            changed,
            UploadStats {
                pages: 1,
                bytes: 10,
                resident: 2
            }
        );
        assert_eq!(table.slot(5), five);
        assert_eq!(table.slot(0), None);
        for id in [2, 5] {
            assert_eq!(memory[table.slot(id).unwrap()], Some(id));
        }
    }

    #[test]
    fn edits_and_partial_upload_failures_cannot_reveal_stale_data() {
        let mut table = PageTable::new(2, 8, 8);
        let mut upload = |_, _| Ok::<_, ()>(());
        table
            .prepare(&mut [request(0, 1.)], 8, &mut upload)
            .unwrap();
        table.invalidate(0);
        assert!(table.slot(0).is_none());
        table
            .prepare(&mut [request(0, 1.)], 8, &mut upload)
            .unwrap();
        assert!(table
            .prepare(&mut [request(1, 2.)], 8, |_, _| Err(()))
            .is_err());
        assert_eq!((table.slot(0), table.slot(1)), (None, None));
        table
            .prepare(&mut [request(1, 2.)], 8, &mut upload)
            .unwrap();
        assert_eq!(table.slot(1), Some(0));
    }

    #[test]
    fn a_budget_change_only_reuploads_evicted_slots() {
        let mut table = PageTable::new(3, 8, 24);
        let mut demand = [request(0, 3.), request(1, 2.), request(2, 1.)];
        for (bytes, uploads, resident) in [(24, 3, 3), (9, 0, 1), (16, 1, 2), (0, 0, 0), (32, 3, 3)]
        {
            table.set_memory_limit(bytes);
            let stats = table
                .prepare(&mut demand, 24, |slot, _| {
                    assert!(slot < bytes / 8);
                    Ok::<_, ()>(())
                })
                .unwrap();
            assert_eq!((stats.pages, stats.resident), (uploads, resident));
            for i in 0..3 {
                assert_eq!(table.slot(i), (i < resident).then_some(i));
            }
        }
    }

    #[test]
    fn invalid_requests_and_undersized_pools_keep_the_base() {
        for (count, page, limit) in [(0, 1, 1), (1, 0, 9), (1, 2, 1), (1, 1, 1)] {
            let mut table = PageTable::new(count, page, limit);
            let stats = table
                .prepare(
                    &mut [request(1, 1.), request(0, f64::NAN), request(0, -1.)],
                    10,
                    |_, _| Err(()),
                )
                .unwrap();
            assert_eq!(stats, UploadStats::default());
        }
    }
}
