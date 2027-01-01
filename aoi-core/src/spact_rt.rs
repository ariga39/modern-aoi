use crate::adapter::Result;
use aoi_assets::spact::Script;

/// The title maps emitted instructions to media. WAIT consumes logical ticks.
pub struct Timeline<'a> {
    lines: &'a [String],
    pc: usize,
    wait: u32,
}
pub struct Tick(pub u32);
impl<'a> Timeline<'a> {
    pub fn new(script: &'a Script, track: u32) -> Result<Self> {
        Ok(Self {
            lines: script.tracks.get(&track).ok_or("missing track")?,
            pc: 0,
            wait: 0,
        })
    }
    pub fn step(&mut self, Tick(mut n): Tick) -> Result<Vec<&'a str>> {
        let mut out = Vec::new();
        while n > 0 && self.pc < self.lines.len() {
            if self.wait > 0 {
                let elapsed = n.min(self.wait);
                self.wait -= elapsed;
                n -= elapsed;
                if self.wait > 0 || n == 0 {
                    break;
                }
            }
            let line = &self.lines[self.pc];
            if let Some(delay) = line.strip_prefix("WAIT ") {
                self.wait = delay.trim().parse()?
            } else {
                out.push(line.as_str());
            }
            self.pc += 1;
        }
        Ok(out)
    }
}
#[test]
fn freeze() {
    let script = aoi_assets::spact::script(
        b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 1\nTL 0 1 1\nSP 0 A\nWAIT 2\nSP 0 B",
    )
    .unwrap();
    let mut t = Timeline::new(&script, 0).unwrap();
    assert!(t.step(Tick(0)).unwrap().is_empty());
    assert_eq!(t.step(Tick(1)).unwrap(), ["SP 0 A"]);
    assert!(t.step(Tick(1)).unwrap().is_empty());
    assert_eq!(t.step(Tick(1)).unwrap(), ["SP 0 B"]);
}
