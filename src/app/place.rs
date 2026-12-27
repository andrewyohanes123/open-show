//! Where the service is in the schedule.

/// An entry of the schedule or, once that entry is gone or something from the
/// library took its turn, the gap before entry `index`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    index: usize,
    on_entry: bool,
}

impl Place {
    pub fn at(index: usize) -> Self {
        Self { index, on_entry: true }
    }

    pub fn before(index: usize) -> Self {
        Self { index, on_entry: false }
    }

    pub fn entry(self) -> Option<usize> {
        self.on_entry.then_some(self.index)
    }

    /// The entry that follows, or the one before it.
    pub fn neighbour(self, forward: bool) -> Option<usize> {
        match (forward, self.on_entry) {
            (true, true) => Some(self.index + 1),
            (true, false) => Some(self.index),
            (false, _) => self.index.checked_sub(1),
        }
    }

    /// Something that is not in the schedule comes after this entry.
    pub fn leave(self) -> Self {
        if self.on_entry { Self::before(self.index + 1) } else { self }
    }

    pub fn removed(&mut self, index: usize) {
        if index < self.index {
            self.index -= 1;
        } else if index == self.index {
            self.on_entry = false;
        }
    }

    pub fn inserted(&mut self, index: usize) {
        if index < self.index || (self.on_entry && index == self.index) {
            self.index += 1;
        }
    }

    pub fn moved(&mut self, from: usize, to: usize) {
        if *self == Self::at(from) {
            self.index = to;
        } else {
            self.removed(from);
            self.inserted(to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Place;

    #[test]
    fn a_gap_lies_between_its_neighbours() {
        let entry = Place::at(2);
        assert_eq!((entry.neighbour(false), entry.neighbour(true)), (Some(1), Some(3)));
        let gap = entry.leave();
        assert_eq!((gap.entry(), gap.leave()), (None, gap));
        assert_eq!((gap.neighbour(false), gap.neighbour(true)), (Some(2), Some(3)));
        let start = Place::default();
        assert_eq!((start.neighbour(false), start.neighbour(true)), (None, Some(0)));
    }

    #[test]
    fn a_place_follows_its_entry() {
        // Moves every entry of a schedule to every place and looks it up again.
        for from in 0..4 {
            for to in 0..4 {
                let mut order = vec![0, 1, 2, 3];
                let entry = order.remove(from);
                order.insert(to, entry);
                for index in 0..4 {
                    let mut place = Place::at(index);
                    place.moved(from, to);
                    assert_eq!(order[place.entry().unwrap()], index, "{from} to {to}");
                }
            }
        }
        let mut place = Place::at(2);
        place.removed(3);
        assert_eq!(place, Place::at(2));
        place.removed(0);
        assert_eq!(place, Place::at(1));
        place.removed(1);
        assert_eq!(place, Place::before(1));
    }
}
