use aoi_core::adapter::Result;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

#[cfg(windows)]
mod native;

#[derive(Default)]
pub struct Output {
    pub frame: Vec<u8>,
    pub pcm: Vec<[f32; 2]>,
    pub eof: bool,
}

#[derive(Default, Clone, Copy)]
pub struct Format {
    pub width: u32,
    pub height: u32,
    pub sample_rate: u32,
}

impl Format {
    fn frame_bytes(self) -> Result<usize> {
        let pixels = u64::from(self.width) * u64::from(self.height);
        if !(1..=33_554_432).contains(&pixels) || self.sample_rate > 384000 {
            return Err("invalid movie dimensions or sample rate".into());
        }
        Ok(pixels as usize * 4)
    }
}

pub struct MovieSession {
    pub id: i64,
    pub format: Format,
    decoder: Box<dyn Decoder>,
}

trait Decoder {
    fn poll(&mut self, elapsed: f64, format: Format) -> Result<Output>;
}

impl MovieSession {
    pub fn open(root: &Path, name: &str, id: i64) -> Result<Self> {
        if name.contains(':')
            || name
                .split(['/', '\\'])
                .any(|s| matches!(s, "" | "." | ".."))
        {
            return Err("invalid movie path".into());
        }
        let path = root.join(name).canonicalize()?;
        if !path.starts_with(root) || !path.is_file() {
            return Err("movie outside game directory".into());
        }
        let mut file = File::open(&path)?;
        let mut magic = [0; 8];
        file.read_exact(&mut magic)?;
        let (format, decoder): (Format, Box<dyn Decoder>) = if &magic == b"AOIMOV01" {
            let (format, stream) = Frames::open(file)?;
            (format, Box::new(stream))
        } else {
            #[cfg(windows)]
            {
                let mut header = [0; 16];
                header[..8].copy_from_slice(&magic);
                file.read_exact(&mut header[8..])?;
                let (format, stream) = native::Reader::open(&path, header)?;
                (format, Box::new(stream))
            }
            #[cfg(not(windows))]
            return Err("unsupported movie format".into());
        };
        Ok(Self {
            id,
            format,
            decoder,
        })
    }

    pub fn poll(&mut self, elapsed: f64) -> Result<Output> {
        if !elapsed.is_finite() || elapsed < 0.0 {
            return Err("invalid movie time".into());
        }
        self.decoder.poll(elapsed, self.format)
    }
}

fn stereo(bytes: &[u8]) -> Result<Vec<[f32; 2]>> {
    let (pairs, rest) = bytes.as_chunks::<8>();
    if !rest.is_empty() {
        return Err("truncated audio".into());
    }
    pairs
        .iter()
        .map(|pair| {
            let [a, b] = *pair.as_chunks::<4>().0.first_chunk::<2>().unwrap();
            let sample = [f32::from_le_bytes(a), f32::from_le_bytes(b)];
            if !sample.iter().all(|v| v.is_finite()) {
                return Err("invalid audio sample".into());
            }
            Ok(sample)
        })
        .collect()
}

struct Frames {
    file: File,
    fps: f64,
    count: u32,
    next: u32,
    samples: u32,
    cursor: u32,
}

impl Frames {
    fn open(mut file: File) -> Result<(Format, Self)> {
        let mut header = [0; 28];
        file.read_exact(&mut header)?;
        let [width, height, num, den, count, rate, samples] = header
            .as_chunks::<4>()
            .0
            .first_chunk::<7>()
            .unwrap()
            .map(u32::from_le_bytes);
        let format = Format {
            width,
            height,
            sample_rate: rate,
        };
        let size = format.frame_bytes()? as u64;
        if num == 0
            || den == 0
            || count == 0
            || (samples != 0 && rate == 0)
            || file.metadata()?.len() != 36 + size * u64::from(count) + 8 * u64::from(samples)
        {
            return Err("invalid movie header or length".into());
        }
        Ok((
            format,
            Self {
                file,
                fps: num as f64 / den as f64,
                count,
                next: 0,
                samples,
                cursor: 0,
            },
        ))
    }

    fn read(&mut self, offset: u64, len: usize) -> Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(offset))?;
        let mut bytes = vec![0; len];
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

impl Decoder for Frames {
    fn poll(&mut self, elapsed: f64, format: Format) -> Result<Output> {
        let size = format.frame_bytes()? as u64;
        let mut out = Output::default();
        let index = ((elapsed * self.fps) as u32).min(self.count - 1);
        if index >= self.next {
            out.frame = self.read(36 + size * u64::from(index), size as usize)?;
            self.next = index + 1;
        }
        let rate = format.sample_rate as f64;
        self.cursor = self.cursor.max((elapsed * rate) as u32);
        let end = (((elapsed + 0.1) * rate) as u32).min(self.samples);
        if end > self.cursor {
            let bytes = self.read(
                36 + size * u64::from(self.count) + 8 * u64::from(self.cursor),
                (end - self.cursor) as usize * 8,
            )?;
            out.pcm = stereo(&bytes)?;
            self.cursor = end;
        }
        out.eof = elapsed * self.fps >= self.count as f64 && elapsed * rate >= self.samples as f64;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_timing_and_errors() -> Result<()> {
        let root = std::env::temp_dir()
            .canonicalize()?
            .join(format!("aoi-movie-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        let path = root.join("clip");
        let mut data = b"AOIMOV01".to_vec();
        data.extend(
            [1u32, 1, 2, 1, 2, 8000, 1]
                .into_iter()
                .flat_map(u32::to_le_bytes),
        );
        data.extend([1, 2, 3, 255, 5, 6, 7, 255]);
        data.extend([0.5f32, -0.25].into_iter().flat_map(f32::to_le_bytes));
        std::fs::write(&path, &data)?;
        let mut movie = MovieSession::open(&root, "clip", 42)?;
        let first = movie.poll(0.)?;
        assert_eq!(first.frame, [1, 2, 3, 255]);
        assert_eq!(first.pcm, [[0.5, -0.25]]);
        assert!(!first.eof);
        assert!(movie.poll(0.25)?.frame.is_empty());
        assert_eq!(movie.poll(0.5)?.frame, [5, 6, 7, 255]);
        assert!(movie.poll(1.)?.eof);
        drop(movie);
        for bad in [
            "missing",
            "../clip",
            "sub/../clip",
            r"..\clip",
            "/clip",
            "x:clip",
            path.to_str().unwrap(),
        ] {
            assert!(MovieSession::open(&root, bad, 0).is_err());
        }
        std::fs::write(&path, &data[0..38])?;
        assert!(MovieSession::open(&root, "clip", 0).is_err());
        std::fs::remove_file(path)?;
        std::fs::remove_dir(root)?;
        Ok(())
    }
}
