// SPDX-License-Identifier: MIT
//! DIV and TIMA: one 16-bit counter of CPU clocks; DIV is its high byte, TIMA counts the falling
//! edges of one of its bits (TAC). Computed in closed form between catch-ups, so the timer costs
//! nothing while nobody looks at it.

/// The counter bit TIMA follows for each TAC frequency (4096, 262144, 65536, 16384 Hz).
const TAC_BIT: [u32; 4] = [9, 3, 5, 7];

#[derive(Debug, Clone)]
pub struct Timer {
    /// CPU clocks (4 per machine cycle, in either speed) at which the counter was 0.
    base: u64,
    /// The CPU clock the timer is caught up to.
    now: u64,
    pub tima: u8,
    pub tma: u8,
    pub tac: u8,
    /// TIMA overflowed at this clock: it reads 0 for one machine cycle, then TMA is loaded and
    /// the interrupt raised.
    reload_at: Option<u64>,
    /// The clock of the last reload: writes in that machine cycle meet it (a TIMA write is lost,
    /// a TMA write is loaded too).
    reloaded_at: Option<u64>,
}

impl Default for Timer {
    fn default() -> Timer {
        Timer {
            // The value the CGB boot ROM leaves (DIV reads 0x1E at the cartridge's entry; the
            // low byte is not observable without timing tests).
            base: 0u64.wrapping_sub(0x1ea0),
            now: 0,
            tima: 0,
            tma: 0,
            tac: 0xf8,
            reload_at: None,
            reloaded_at: None,
        }
    }
}

impl Timer {
    fn counter_at(&self, clock: u64) -> u64 {
        clock.wrapping_sub(self.base)
    }

    pub fn div(&self) -> u8 {
        (self.counter_at(self.now) >> 8) as u8
    }

    /// The internal counter as it is now (the APU's frame sequencer follows one of its bits).
    pub fn counter(&self) -> u16 {
        self.counter_at(self.now) as u16
    }

    fn enabled(&self) -> bool {
        self.tac & 4 != 0
    }

    fn bit(&self) -> u32 {
        TAC_BIT[(self.tac & 3) as usize]
    }

    /// Runs to `clock` (CPU clocks); returns true when the timer interrupt was raised.
    pub fn advance(&mut self, clock: u64) -> bool {
        let mut irq = false;
        while self.now < clock {
            if let Some(at) = self.reload_at {
                if at + 4 <= clock {
                    // The reload happens one machine cycle after the overflow.
                    self.advance_counting(at + 4);
                    self.tima = self.tma;
                    self.reload_at = None;
                    self.reloaded_at = Some(at + 4);
                    irq = true;
                    continue;
                }
                self.now = clock;
                break;
            }
            self.advance_counting(clock);
        }
        irq
    }

    /// Counts TIMA increments up to `to` (or up to the first overflow).
    fn advance_counting(&mut self, to: u64) {
        if !self.enabled() || self.reload_at.is_some() {
            self.now = to;
            return;
        }
        let shift = self.bit() + 1;
        let c0 = self.counter_at(self.now);
        let c1 = self.counter_at(to);
        let edges = (c1 >> shift).wrapping_sub(c0 >> shift);
        let room = 0x100 - u64::from(self.tima);
        if edges < room {
            self.tima += edges as u8;
            self.now = to;
        } else {
            // The edge that overflows: the (room)th one after c0.
            let edge_counter = ((c0 >> shift) + room) << shift;
            let at = self.base.wrapping_add(edge_counter);
            self.tima = 0;
            self.reload_at = Some(at);
            self.now = at;
        }
    }

    /// The next CPU clock at which `advance` will raise the interrupt, if any.
    pub fn next_irq(&self) -> Option<u64> {
        if let Some(at) = self.reload_at {
            return Some(at + 4);
        }
        if !self.enabled() {
            return None;
        }
        let shift = self.bit() + 1;
        let c0 = self.counter_at(self.now);
        let room = 0x100 - u64::from(self.tima);
        let edge_counter = ((c0 >> shift) + room) << shift;
        Some(self.base.wrapping_add(edge_counter) + 4)
    }

    /// The selected bit is 1 and the timer enabled: a change that drops this signal counts.
    fn signal(&self) -> bool {
        self.enabled() && (self.counter_at(self.now) >> self.bit()) & 1 != 0
    }

    fn falling_edge(&mut self) {
        let (t, overflow) = self.tima.overflowing_add(1);
        self.tima = t;
        if overflow {
            self.reload_at = Some(self.now);
        }
    }

    /// DIV written (any value resets the counter). Caught up to `now` first.
    pub fn write_div(&mut self) {
        let before = self.signal();
        self.base = self.now;
        if before {
            self.falling_edge();
        }
    }

    /// Whether the reload happened in the machine cycle that ends now.
    fn reloading_now(&self) -> bool {
        self.reloaded_at == Some(self.now)
    }

    pub fn write_tima(&mut self, v: u8) {
        if self.reloading_now() {
            // The reload wins.
            return;
        }
        // A write during the cycle of the overflow cancels the reload.
        self.reload_at = None;
        self.tima = v;
    }

    pub fn write_tma(&mut self, v: u8) {
        self.tma = v;
        if self.reloading_now() {
            self.tima = v;
        }
    }

    pub fn write_tac(&mut self, v: u8) {
        let before = self.signal();
        self.tac = 0xf8 | (v & 7);
        if before && !self.signal() {
            self.falling_edge();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_overflows() {
        let mut t = Timer::default();
        t.advance(0);
        t.write_div();
        t.write_tac(0x05); // 262144 Hz: every 16 clocks
        t.write_tma(0xf0);
        t.write_tima(0xfe);
        assert!(!t.advance(16));
        assert_eq!(t.tima, 0xff);
        assert_eq!(t.next_irq(), Some(32 + 4));
        assert!(!t.advance(33));
        assert_eq!(t.tima, 0);
        assert!(t.advance(36));
        assert_eq!(t.tima, 0xf0);
    }

    #[test]
    fn div_reset_counts_an_edge() {
        let mut t = Timer::default();
        t.advance(0);
        t.write_div();
        t.write_tac(0x05);
        t.advance(8); // bit 3 set
        t.write_div();
        assert_eq!(t.tima, 1);
        assert_eq!(t.div(), 0);
    }
}
