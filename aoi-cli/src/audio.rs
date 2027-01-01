use super::Result;
use std::{
    collections::BTreeSet,
    io::{Cursor, ErrorKind},
    path::Path,
};
use symphonia::{
    core::{
        codecs::{CODEC_TYPE_PCM_S16LE, CODEC_TYPE_PCM_U8, CODEC_TYPE_VORBIS},
        errors::Error,
        io::MediaSourceStream,
        probe::Hint,
    },
    default::{get_codecs, get_probe},
};
#[derive(Default)]
pub struct Audit<'a> {
    pub headers: usize,
    pub decoded: usize,
    volumes: BTreeSet<&'a Path>,
}
impl<'a> Audit<'a> {
    pub fn check(&mut self, path: &'a Path, data: Vec<u8>, wav: bool) -> Result<()> {
        if wav
            && (data.len() < 12
                || &data[..4] != b"RIFF"
                || u32::from_le_bytes(data[4..8].try_into()?) as usize != data.len() - 8)
        {
            return Err("invalid RIFF length".into());
        }
        if !wav && !data.starts_with(b"OggS") {
            return Err("missing Ogg capture pattern".into());
        }
        let stream = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
        let mut reader = get_probe()
            .format(
                &Hint::new(),
                stream,
                &Default::default(),
                &Default::default(),
            )?
            .format;
        let track = reader.default_track().ok_or("missing audio track")?;
        let params = &track.codec_params;
        let expected_codec = if wav {
            matches!(params.codec, CODEC_TYPE_PCM_U8 | CODEC_TYPE_PCM_S16LE)
        } else {
            params.codec == CODEC_TYPE_VORBIS
        };
        if !expected_codec
            || params.sample_rate.unwrap_or_default() == 0
            || params.channels.is_none()
        {
            return Err("unexpected audio format".into());
        }
        self.headers += 1;
        // Decode every PCM stream and one Vorbis stream per physical volume.
        if !self.volumes.insert(path) && !wav {
            return Ok(());
        }
        let id = track.id;
        let mut decoder = get_codecs().make(params, &Default::default())?;
        let mut frames = 0;
        loop {
            match reader.next_packet() {
                Ok(p) if p.track_id() == id => frames += decoder.decode(&p)?.frames(),
                Ok(_) => continue,
                Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e.into()),
            }
        }
        if frames == 0 {
            return Err("empty audio stream".into());
        }
        self.decoded += 1;
        Ok(())
    }
}
