//! A list of names, each with its number. Numbers are given in the order names are added, and that is the only order
//! anybody sees.

/// An empty place in the index.
const FREE: u32 = u32::MAX;

/// Names in one long text, with an index by a fixed function of the name, so that a lookup is fast and every computer
/// does the same.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    text: String,
    ends: Vec<u32>,
    places: Vec<u32>,
}

impl Names {
    pub fn len(&self) -> u32 {
        self.ends.len() as u32
    }

    /// The name with this number.
    pub fn name(&self, number: u32) -> &str {
        let at = number as usize;
        let from = if at == 0 { 0 } else { self.ends[at - 1] };
        &self.text[from as usize..self.ends[at] as usize]
    }

    pub fn find(&self, name: &str) -> Option<u32> {
        if self.places.is_empty() {
            return None;
        }
        match self.places[self.place(name)] {
            FREE => None,
            number => Some(number),
        }
    }

    /// The number of a name, which is a new one unless the name is already here.
    pub fn add(&mut self, name: &str) -> u32 {
        // At most half of the places are taken, so that a search for a free one is short.
        if self.places.len() < 2 * (self.ends.len() + 1) {
            self.grow();
        }
        let place = self.place(name);
        if self.places[place] == FREE {
            self.places[place] = self.len();
            self.text.push_str(name);
            self.ends.push(self.text.len() as u32);
        }
        self.places[place]
    }

    /// Where the name is, or the free place where it would go.
    fn place(&self, name: &str) -> usize {
        let last = self.places.len() - 1;
        let mut at = scatter(name) as usize & last;
        while self.places[at] != FREE && self.name(self.places[at]) != name {
            at = (at + 1) & last;
        }
        at
    }

    fn grow(&mut self) {
        let size = (4 * (self.ends.len() + 1)).next_power_of_two();
        self.places = vec![FREE; size];
        for number in 0..self.len() {
            let place = self.place(self.name(number));
            self.places[place] = number;
        }
    }
}

/// FNV-1a, a well-known way to spread names over numbers. A stranger who picks names that collide slows only himself:
/// a game has room for a few thousand names at most.
fn scatter(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keep_their_numbers() {
        let mut names = Names::default();
        assert_eq!(names.find("a"), None);
        for i in 0..1_000_u32 {
            assert_eq!(names.add(&format!("n{i}")), i);
        }
        for i in 0..1_000_u32 {
            assert_eq!(names.add(&format!("n{i}")), i);
            assert_eq!(names.find(&format!("n{i}")), Some(i));
            assert_eq!(names.name(i), format!("n{i}"));
        }
        assert_eq!((names.find("n1000"), names.len()), (None, 1_000));
    }
}
