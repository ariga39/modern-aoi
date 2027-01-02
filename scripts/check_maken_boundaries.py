"""Check the Maken board interface from a sibling module."""

from boundary_probe import ROOT, check

SOURCE = ROOT / "titles/maken/src"
CONTROL = "fn probe(b: &battle_map::Board, d: &Data, p: &Progress) { let _ = b.snapshot(d, p).entrance(0); }"
RAW = "fn probe(b: &battle_map::Board) { let _ = b.map.points[0]; }"

if __name__ == "__main__":
    cases = [
        ("snapshot", None, CONTROL),
        ("private map", "E0616", RAW),
    ]
    check("aoi-title-maken", SOURCE, {"aoi_assets", "aoi_core", "aoi_maken_domain"},
          [(name, code, "mod sibling { use super::*; " + body + " }") for name, code, body in cases])
