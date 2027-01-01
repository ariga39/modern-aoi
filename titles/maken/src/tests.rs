use super::*;
use aoi_core::{session::GameSession, ui::contract::validate_blueprint_contract};
use std::{fs, path::Path};

fn volume(path: &Path, part: u8, files: &[(&str, Vec<u8>)]) -> io::Result<()> {
    let list = path.extension().unwrap() == "vfl";
    let size = 23 * files.len();
    let mut b = vec![0; 24 + size];
    b[..4].copy_from_slice(if list { b"VL\0\x02" } else { b"VF\0\x02" });
    b[4] = files.len() as u8;
    b[6] = 23;
    b[8..12].copy_from_slice(&(size as u32).to_le_bytes());
    for (i, (name, _)) in files.iter().enumerate() {
        let pos = 16 + i * 23;
        let offset = (b.len() - 24 - size) / 2;
        b[pos..pos + 4].copy_from_slice(&(offset as u32).to_le_bytes());
        b.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    let units = (b.len() - 24 - size) / 2;
    b[16 + size..20 + size].copy_from_slice(&(units as u32).to_le_bytes());
    for (i, (_, data)) in files.iter().enumerate() {
        let pos = 16 + i * 23;
        let start = b.len() as u32;
        b[pos + 10..pos + 14].copy_from_slice(&start.to_le_bytes());
        for j in [14, 18] {
            b[pos + j..pos + j + 4].copy_from_slice(&(data.len() as u32).to_le_bytes());
        }
        b[pos + 22] = part;
        if !list {
            b.extend(data);
        }
    }
    let end = b.len() as u32;
    b[12..16].copy_from_slice(&end.to_le_bytes());
    fs::write(path, b)
}

fn script(encoded: &[u8]) -> Vec<u8> {
    let mut b: Vec<_> = "AOIMY01\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    b.resize(64, 0);
    b[19] = 1;
    b[24] = b'A';
    b[59] = 64;
    b[63] = encoded.len() as u8;
    b.extend(encoded);
    b
}
fn matrix(schema: &str) -> Vec<u8> {
    let mut b = vec![255; 4 * schema.len()];
    b.extend([255; 4]);
    b.extend(schema.bytes().map(|c| if c == b'S' { 255 } else { 1 }));
    for _ in 0..2 {
        b.extend((schema.len() as u32).to_le_bytes());
    }
    b
}
fn fixture(dir: &Path) -> io::Result<Mount> {
    // An event named "a" points to entry zero of the synthetic script.
    let mut events = matrix("SSI");
    let pool: Vec<_> = "a\x000m0.box\0"
        .encode_utf16()
        .flat_map(|v| (!v).to_le_bytes())
        .collect();
    events.splice(12..16, pool);
    events[4..8].copy_from_slice(&(!4u32).to_le_bytes());
    volume(
        &dir.join("obj.vfs"),
        0,
        &[
            ("evntbox.obj", events),
            ("dungeon.obj", matrix("ISSIIIIIIISSIIIIIS")),
            ("calendar.obj", matrix("IIIIIIIIIIIIIIIIIIIIIIII")),
            ("excg.obj", matrix("SIII")),
            ("exevnta.obj", matrix("SIIISISISS")),
            ("exevntb.obj", matrix("SIIISISISS")),
            // Encoded event call and exit.
            (
                "pro.box",
                script(&[162, 8, 241, 70, 86, 183, 8, 214, 48, 130, 239]),
            ),
            ("init.box", script(&[71, 138, 14, 193])),
        ],
    )?;
    let base = [("0m0.box", script(&[180]))];
    volume(&dir.join("box.vfl"), b'A', &base)?;
    volume(&dir.join("boxA.vfs"), b'A', &base)?;
    // The override supplies one message, "A", followed by an exit.
    volume(
        &dir.join("up2.vfs"),
        0,
        &[
            ("0m0.box", script(&[206, 2, 15, 248, 169, 77, 248])),
            ("extra.bin", vec![3]),
        ],
    )?;
    (CONFIG.mount)(dir)
}

#[test]
fn load_and_validate() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let m = fixture(tmp.path())?;
    assert_eq!(m.origin("box", "0m0.box"), m.origin("up2", "0m0.box"));
    assert_eq!(m.read("up2", "extra.bin")?, [3]);
    let data = Data::load(&m)?;
    assert_eq!(data.program.len(), 3);
    assert_eq!(data.tables.len(), 6);
    assert!(data.validate_state(&json!({"screen":"Title"})).is_err());
    assert!(data.validate_state(&json!("unknown")).is_err());
    let mut profile = Profile::open(tmp.path())?;
    let mut progress = Progress::default();
    for target in ["logo:skip", "advance", "title:start"] {
        data.apply_action(
            &mut progress,
            &mut profile,
            &Default::default(),
            &SemanticAction {
                target: target.into(),
                ..Default::default()
            },
        )?;
        data.validate_state(&progress.title_state)?;
        assert!(progress.vm.valid_for(data.program()));
        if target == "logo:skip" {
            assert!(matches!(progress.boundary, Boundary::Line(_)));
        } else {
            assert!(profile.save(0, String::new(), &progress).is_err());
        }
    }
    assert!(matches!(progress.boundary,Boundary::Custom(ref id) if id=="equipment"));
    assert!(profile.load(0)?.is_none());
    volume(
        &tmp.path().join("up3.vfs"),
        0,
        &[("dungeon.obj", matrix("S"))],
    )?;
    assert!(Data::load(&(CONFIG.mount)(tmp.path())?).is_err());
    Ok(())
}

fn send(s: &mut GameSession, target: &str, value: u32, screen: &str) -> TitleProjection {
    let r = s.dispatch(SemanticAction {
        target: target.into(),
        value: json!(value),
        ..Default::default()
    });
    assert!(r.diag.accepted, "{}", r.diag.reason);
    let v = r.view.projection;
    assert_eq!(v.screen_id, screen);
    let bp = s.blueprint(screen).unwrap();
    assert_eq!(bp.canvas, (1280, 720));
    assert!(validate_blueprint_contract(&bp, &v).is_empty());
    assert!(!v.available_actions.contains("save"));
    v
}

#[test]
fn boot_and_replay() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let m = fixture(tmp.path())?;
    let profile = tempfile::tempdir()?;
    let open = || {
        GameSession::new(
            Box::new(Data::load(&m)?),
            Profile::open(profile.path())?,
            Default::default(),
            Default::default(),
        )
    };
    let mut s = open()?;
    assert_eq!(s.observe().projection.screen_id, "Logo");
    assert_eq!(s.take_initial_audio()[0].cue, "logo.wav");
    assert_eq!(
        send(&mut s, "tick", FRAME_TICKS, "Logo").values["logo_frame"],
        1
    );
    assert_eq!(
        send(&mut s, "logo:skip", 0, "Prologue").values["message"],
        "A"
    );
    assert!(
        !s.dispatch(SemanticAction {
            target: "save".into(),
            ..Default::default()
        })
        .diag
        .accepted
    );
    send(&mut s, "advance", 0, "Title");
    let mut s = open()?;
    send(&mut s, "tick", LOGO_TICKS, "Title");
    send(&mut s, "title:prologue", 0, "Prologue");
    send(&mut s, "advance", 0, "Title");
    send(&mut s, "title:start", 0, "Start");
    send(&mut s, "advance", 0, "Title");
    assert_eq!(send(&mut s, "title:quit", 0, "Title").feedback, "quit");
    Ok(())
}
