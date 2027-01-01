use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct Random {
    mt: Vec<u32>,
    index: usize,
    pub cursor: usize,
    pub loop_flag: bool,
}
impl Default for Random {
    fn default() -> Self {
        Self::new(0)
    }
}
impl Random {
    pub fn new(seed: u32) -> Self {
        let mut s = if seed == 0 { 4357 } else { seed };
        let mt = (0..624)
            .map(|_| {
                let hi = s & 0xffff0000;
                s = s.wrapping_mul(69069).wrapping_add(1);
                let word = hi | (s >> 16);
                s = s.wrapping_mul(69069).wrapping_add(1);
                word
            })
            .collect();
        Self {
            mt,
            index: 624,
            cursor: 0,
            loop_flag: false,
        }
    }
    pub fn valid(&self) -> bool {
        self.mt.len() == 624 && self.index <= 624
    }
    pub fn mt_next(&mut self) -> u32 {
        if self.index == 624 {
            for i in 0..624 {
                let y = self.mt[i] & 0x80000000 | self.mt[(i + 1) % 624] & 0x7fffffff;
                self.mt[i] =
                    self.mt[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908b0df } else { 0 };
            }
            self.index = 0;
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c5680;
        y ^= (y << 15) & 0xefc60000;
        y ^ (y >> 18)
    }
    pub fn aoi_random(&mut self, a: u32, b: u32) -> u32 {
        let span = a.abs_diff(b).wrapping_add(1);
        a.min(b) + if span == 0 { 0 } else { self.mt_next() % span }
    }
    pub fn aoi_random_signed(&mut self, a: i32, b: i32) -> i32 {
        let sign = 1 << 31;
        (self.aoi_random(a as u32 ^ sign, b as u32 ^ sign) ^ sign) as i32
    }
    pub fn aoi_random_percent(&mut self, p: i32, max: i32) -> bool {
        p > 0 && (p >= max || self.aoi_random(0, (max - 1) as u32) < p as u32)
    }
    pub fn aoi_card_shuffle(&mut self, cards: &mut [u32], passes: i32) {
        if cards.is_empty() {
            return;
        }
        for _ in 0..passes.max(1) {
            for i in 0..cards.len() - 1 {
                cards.swap(
                    i,
                    self.aoi_random(i as u32, cards.len() as u32 - 1) as usize,
                )
            }
        }
        self.cursor = 0;
        self.loop_flag = false;
    }
    pub fn aoi_card_random_get(&mut self, cards: &[u32]) -> u32 {
        if cards.is_empty() {
            0
        } else {
            cards[self.aoi_random(0, cards.len() as u32 - 1) as usize]
        }
    }
}
#[test]
fn pe_sequences() {
    for (seed, expected) in [
        (
            0,
            [
                0xaae64ac3, 0x5e7c47da, 0xb98e8121, 0xb010f327, 0x92da86b4, 0xcf8f28c4,
            ],
        ),
        (
            1,
            [
                0xd3f6b9e5, 0xef284157, 0x0d3639c7, 0x22f28abf, 0xc8061f7e, 0x57974ebc,
            ],
        ),
        (
            42,
            [
                0xf91ec968, 0x24abc21c, 0xf8454b4c, 0xb9f21df8, 0x60ca30af, 0x2413d93c,
            ],
        ),
        (
            0x12345678,
            [
                0x7899b975, 0xbd008e30, 0x02285c9a, 0xbf44420e, 0x2b02dff2, 0x7bebde32,
            ],
        ),
        (
            u32::MAX,
            [
                0x4ad3d4d0, 0x4c02dc33, 0x7834ab35, 0x9c6ad9c2, 0x8f05c380, 0xb3e7bbee,
            ],
        ),
    ] {
        let mut r = Random::new(seed);
        assert_eq!(std::array::from_fn(|_| r.mt_next()), expected)
    }
    let mut r = Random::new(12345);
    assert_eq!(
        [(0, 9), (10, 20), (20, 10), (5, 5), (0, u32::MAX), (0, 99)]
            .map(|(a, b)| r.aoi_random(a, b)),
        [4, 13, 18, 5, 0, 9]
    );
    assert_eq!(
        [(-10, 10), (10, -10), (-5, -5), (-100, -1)].map(|(a, b)| r.aoi_random_signed(a, b)),
        [-10, 9, -5, -47]
    );
    assert_eq!(
        [
            (0, 100),
            (100, 100),
            (50, 100),
            (50, 100),
            (50, 100),
            (25, 100),
            (75, 100),
            (1, 2)
        ]
        .map(|(a, b)| r.aoi_random_percent(a, b)),
        [false, true, false, true, false, false, true, true]
    );
    let mut r = Random::new(777);
    let mut cards = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    r.aoi_card_shuffle(&mut cards, 1);
    assert_eq!(cards, [8, 6, 5, 1, 7, 9, 10, 3, 2, 4]);
    r.aoi_card_shuffle(&mut cards, 3);
    assert_eq!(cards, [2, 3, 9, 1, 8, 6, 5, 10, 4, 7]);
}
