use crate::registry::Reader;
use aoi_assets::agf;
use aoi_core::{adapter::Result, blueprint::MediaId, streamer::Source};
use godot::{classes::ClassDb, prelude::*};
use std::io::{Cursor, ErrorKind};
use symphonia::{
    core::{audio::SampleBuffer, errors::Error, io::MediaSourceStream, probe::Hint},
    default::{get_codecs, get_probe},
};

pub struct Sprite {
    cell: [f32; 2],
    logical: [usize; 2],
    frame: [usize; 2],
    origin: [f32; 2],
    kind: &'static str,
    pixels: Pixels,
}

enum Pixels {
    Empty,
    Rgba(Vec<u8>),
    Png(Vec<u8>),
}

pub fn decode(read: &Reader, id: &MediaId, source: Source) -> Result<Sprite> {
    let (a, e) = (&id.archive, &id.entry);
    if matches!(source, Source::Archive) {
        let mut raster = agf::decode(&(read.full)(a, e)?)?;
        if let Some(base) = &raster.reference {
            let base = agf::decode(&(read.full)(a, base)?)?;
            raster.synthesize(&base)?;
        }
        for px in raster.bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2)
        }
        return Ok(Sprite {
            cell: raster.cell,
            logical: [raster.width, raster.height],
            frame: raster.frame,
            origin: raster.origin,
            kind: "archive",
            pixels: Pixels::Rgba(raster.bgra),
        });
    }
    let (buf, total) = (read.prefix)(a, e, 128)?;
    let h = agf::header_prefix(&buf, total)?;
    let (kind, pixels) = match source {
        Source::Placeholder => ("placeholder", Pixels::Empty),
        Source::File(path) => ("hd", Pixels::Png(std::fs::read(path)?)),
        Source::Streamer(path) => ("streamer", Pixels::Png(std::fs::read(path)?)),
        Source::Archive => unreachable!(),
    };
    Ok(Sprite {
        cell: h.cell,
        logical: [h.width, h.height],
        frame: h.frame,
        origin: h.origin,
        kind,
        pixels,
    })
}

pub fn upload(sprite: Sprite, generation: u64) -> Result<VarDictionary> {
    let Sprite {
        cell,
        logical,
        frame,
        origin,
        kind,
        pixels,
    } = sprite;
    let mut data = vdict! {
        "cell_w" => cell[0], "cell_h" => cell[1],
        "policy_gen" => generation as i64,
        "logical_w" => logical[0] as i64, "logical_h" => logical[1] as i64,
        "frame_w" => frame[0] as i64, "frame_h" => frame[1] as i64,
        "origin_x" => origin[0], "origin_y" => origin[1],
        "source_kind" => kind, "tex_w" => 0, "tex_h" => 0,
    };
    let mut db = ClassDb::singleton();
    let image = match pixels {
        Pixels::Empty => return Ok(data),
        Pixels::Png(bytes) => {
            let mut image = db.instantiate("Image").to::<Gd<Object>>();
            let err = image
                .call(
                    "load_png_from_buffer",
                    &[PackedByteArray::from(bytes.as_slice()).to_variant()],
                )
                .to::<i64>();
            if err != 0 {
                return Err(format!("PNG load failed ({err})").into());
            }
            data.set("tex_w", &image.call("get_width", &[]));
            data.set("tex_h", &image.call("get_height", &[]));
            image.to_variant()
        }
        Pixels::Rgba(bytes) => {
            let [w, h] = logical.map(|v| v as u32);
            data.set("tex_w", w);
            data.set("tex_h", h);
            let format = db.class_get_integer_constant("Image", "FORMAT_RGBA8");
            db.class_call_static(
                "Image",
                "create_from_data",
                &[
                    w.to_variant(),
                    h.to_variant(),
                    false.to_variant(),
                    format.to_variant(),
                    PackedByteArray::from(bytes.as_slice()).to_variant(),
                ],
            )
        }
    };
    if image.is_nil() {
        return Err("image creation failed".into());
    }
    let texture = db.class_call_static("ImageTexture", "create_from_image", &[image]);
    if texture.is_nil() {
        return Err("texture creation failed".into());
    }
    data.set("texture", &texture);
    Ok(data)
}

pub fn audio(bytes: Vec<u8>) -> Result<Variant> {
    if bytes.starts_with(b"OggS") {
        let native = ClassDb::singleton().class_call_static(
            "AudioStreamOggVorbis",
            "load_from_buffer",
            &[PackedByteArray::from(bytes.as_slice()).to_variant()],
        );
        if !native.is_nil() {
            return Ok(native);
        }
    }
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut reader = get_probe()
        .format(
            &Hint::new(),
            stream,
            &Default::default(),
            &Default::default(),
        )?
        .format;
    let track = reader.default_track().ok_or("no audio track")?;
    let params = &track.codec_params;
    let rate = params.sample_rate.ok_or("missing sample rate")?;
    let channels = params.channels.ok_or("missing channels")?.count();
    if !(1..=2).contains(&channels) || rate == 0 {
        return Err("unsupported audio format".into());
    }
    let id = track.id;
    let mut decoder = get_codecs().make(params, &Default::default())?;
    let mut samples: Option<SampleBuffer<i16>> = None;
    let mut pcm = Vec::new();
    loop {
        match reader.next_packet() {
            Ok(packet) if packet.track_id() == id => {
                let decoded = decoder.decode(&packet)?;
                if decoded.spec().channels.count() != channels || decoded.spec().rate != rate {
                    return Err("audio format changed".into());
                }
                if samples
                    .as_ref()
                    .is_none_or(|b| b.capacity() < decoded.frames() * channels)
                {
                    samples = Some(SampleBuffer::new(
                        decoded.capacity() as u64,
                        *decoded.spec(),
                    ));
                }
                let buf = samples.as_mut().unwrap();
                buf.copy_interleaved_ref(decoded);
                pcm.extend(buf.samples().iter().flat_map(|s| s.to_le_bytes()));
            }
            Ok(_) => continue,
            Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        }
    }
    if pcm.is_empty() {
        return Err("empty audio".into());
    }
    let db = ClassDb::singleton();
    let mut wav = db.instantiate("AudioStreamWAV").to::<Gd<Object>>();
    wav.set(
        "format",
        &db.class_get_integer_constant("AudioStreamWAV", "FORMAT_16_BITS")
            .to_variant(),
    );
    wav.set("stereo", &(channels == 2).to_variant());
    wav.set("mix_rate", &rate.to_variant());
    wav.set("data", &PackedByteArray::from(pcm.as_slice()).to_variant());
    Ok(wav.to_variant())
}
