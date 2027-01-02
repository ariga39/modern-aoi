"""Compile independent mutations at the runtime shell boundary."""

from boundary_probe import check
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "runtime-crux/src"
CASES = [
    ("control", None, "fn probe(s: &Session, r: &mut Request<Movie>) { let _ = s.core.resolve(r, Playback::Cancel); }"),
    ("removed dispatcher", "E0432", "use aoi_core::session::GameSession;"),
    ("private progress", "E0616", "fn probe(m: &mut Model) { m.progress = Progress::default(); }"),
    ("save completion", "E0603", 'fn probe() { let _ = app::Saved(Err("fake".into())); }'),
    ("playback completion", "E0603", "fn probe() { let _ = app::Played(1, Playback::Cancel); }"),
    ("commit receipt", "E0451", "fn probe(profile: Profile) { let _ = app::Committed { profile, merged: false }; }"),
    ("wrong reply", "E0308", "fn probe(s: &Session, r: &mut Request<Movie>) { let _ = s.core.resolve(r, true); }"),
    ("missing handler", "E0004", "fn probe(e: Effect) { match e { Effect::Present(_) | Effect::Movie(_) => () } }"),
]


if __name__ == "__main__":
    check("aoi-runtime-crux", SOURCE, {"aoi_core", "crux_core", "tempfile"}, CASES)
