// SPDX-License-Identifier: MIT
//! The two clocks: machine cycles (what the CPU and lifted code count: 4 CPU clocks each, in either
//! speed) and dots (the PPU's and the APU's 4 194 304 Hz). A machine cycle is 4 dots, or 2 in the
//! Color Game Boy's double speed mode; the speed only changes at `stop`.

#[derive(Debug, Clone, Default)]
pub struct Clock {
    base_cycles: u64,
    base_dots: u64,
    double: bool,
}

impl Clock {
    pub fn double(&self) -> bool {
        self.double
    }

    fn dots_per_cycle(&self) -> u64 {
        if self.double {
            2
        } else {
            4
        }
    }

    /// Dots at machine cycle `cycles`.
    pub fn dots(&self, cycles: u64) -> u64 {
        self.base_dots + (cycles - self.base_cycles) * self.dots_per_cycle()
    }

    /// The first machine cycle at or after dot `dots`.
    pub fn cycles_at(&self, dots: u64) -> u64 {
        if dots <= self.base_dots {
            return self.base_cycles;
        }
        self.base_cycles + (dots - self.base_dots).div_ceil(self.dots_per_cycle())
    }

    /// Switches the speed at machine cycle `cycles`.
    pub fn set_double(&mut self, cycles: u64, double: bool) {
        self.base_dots = self.dots(cycles);
        self.base_cycles = cycles;
        self.double = double;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds() {
        let mut c = Clock::default();
        assert_eq!(c.dots(10), 40);
        assert_eq!(c.cycles_at(41), 11);
        c.set_double(10, true);
        assert_eq!(c.dots(12), 44);
        assert_eq!(c.cycles_at(45), 13);
        assert_eq!(c.cycles_at(30), 10);
    }
}
