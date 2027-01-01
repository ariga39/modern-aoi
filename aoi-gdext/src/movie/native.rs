use super::{Decoder, Format, Output, Result, stereo};
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{Foundation::RPC_E_CHANGED_MODE, Media::MediaFoundation::*, System::Com::*},
    core::{Interface, PCWSTR, w},
};

const ASF_HEADER: [u8; 16] = [
    0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0x00, 0xaa, 0x00, 0x62, 0xce, 0x6c,
];
const ASF_DATA: [u8; 16] = [
    0x36, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0, 0xaa, 0, 0x62, 0xce, 0x6c,
];
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

struct Platform {
    com: bool,
}
impl Platform {
    fn start() -> Result<Self> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr != RPC_E_CHANGED_MODE {
                hr.ok()?;
            }
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                if hr.is_ok() {
                    CoUninitialize();
                }
                return Err(e.into());
            }
            Ok(Self { com: hr.is_ok() })
        }
    }
}
impl Drop for Platform {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            if self.com {
                CoUninitialize();
            }
        }
    }
}

#[derive(Default)]
struct Track {
    pending: Option<(f64, IMFSample)>,
    ended: bool,
    end_time: f64,
}

impl Track {
    fn due(
        &mut self,
        reader: &IMFSourceReader,
        stream: u32,
        until: f64,
    ) -> Result<Option<(f64, IMFSample)>> {
        while self.pending.is_none() && !self.ended {
            let (mut flags, mut ts, mut sample) = (0, 0, None);
            unsafe {
                reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )?;
            }
            if flags
                & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0) as u32
                != 0
            {
                return Err("movie stream failed or changed format".into());
            }
            self.ended = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
            self.pending = sample.map(|s| (ts as f64 / 1e7, s));
        }
        if let Some((ts, s)) = &self.pending
            && *ts <= until
        {
            self.end_time = *ts + unsafe { s.GetSampleDuration().unwrap_or(0) } as f64 / 1e7;
            return Ok(self.pending.take());
        }
        Ok(None)
    }

    fn done(&self, elapsed: f64) -> bool {
        self.ended && self.pending.is_none() && elapsed >= self.end_time
    }
}

// Fields drop in declaration order, keeping MF and COM alive through the last sample.
pub(super) struct Reader {
    video: Track,
    audio: Track,
    reader: IMFSourceReader,
    stride: i32,
    cursor: u64,
    seen: bool,
    _platform: Platform,
}

fn read_at<const N: usize>(stream: &IMFByteStream, offset: u64) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    let mut read = 0;
    unsafe {
        stream.SetCurrentPosition(offset)?;
        stream.Read(&mut bytes, &mut read)?;
    }
    if read as usize != N {
        return Err("truncated ASF header".into());
    }
    Ok(bytes)
}

// Some ASF headers have the upper bit set in both the size and object count.
// Validate every object boundary before normalizing the two fields in a private stream.
fn asf_stream(source: IMFByteStream) -> Result<IMFByteStream> {
    let size = u64::from_le_bytes(read_at(&source, 16)?);
    let count = u32::from_le_bytes(read_at(&source, 24)?);
    if size <= i64::MAX as u64 || count <= i32::MAX as u32 {
        unsafe {
            source.SetCurrentPosition(0)?;
        }
        return Ok(source);
    }
    let size = size & i64::MAX as u64;
    let count = count & i32::MAX as u32;
    let length = unsafe { source.GetLength()? };
    let mut offset = 30u64;
    if size + 24 > length || count == 0 || offset + u64::from(count) * 24 > size {
        return Err("invalid ASF header size".into());
    }
    for _ in 0..count {
        let len = u64::from_le_bytes(read_at(&source, offset + 16)?);
        if len < 24 || len > size - offset {
            return Err("invalid ASF object size".into());
        }
        offset += len;
    }
    if offset != size || read_at::<16>(&source, size)? != ASF_DATA {
        return Err("invalid ASF data boundary".into());
    }
    unsafe {
        let temp = MFCreateTempFile(
            MF_ACCESSMODE_READWRITE,
            MF_OPENMODE_DELETE_IF_EXIST,
            MF_FILEFLAGS_NONE,
        )?;
        source.SetCurrentPosition(0)?;
        let mut buffer = vec![0; 256 * 1024];
        let mut copied = 0;
        while copied < length {
            let mut n = 0;
            source.Read(&mut buffer, &mut n)?;
            if n == 0 || (copied == 0 && n < 28) {
                return Err("truncated ASF stream".into());
            }
            if copied == 0 {
                buffer[16..24].copy_from_slice(&size.to_le_bytes());
                buffer[24..28].copy_from_slice(&count.to_le_bytes());
            }
            if temp.Write(&buffer[..n as usize])? != n {
                return Err("short ASF write".into());
            }
            copied += u64::from(n);
        }
        temp.SetCurrentPosition(0)?;
        Ok(temp)
    }
}

impl Reader {
    pub(super) fn open(path: &Path, header: [u8; 16]) -> Result<(Format, Self)> {
        let platform = Platform::start()?;
        // Source Reader treats a Win32 extended drive prefix as a network URL.
        let mut url: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        if matches!(path.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(),std::path::Prefix::VerbatimDisk(_)))
        {
            url.drain(..4);
        }
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.ok_or("missing movie attributes")?;
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let url = PCWSTR(url.as_ptr());
            let reader = if header == ASF_HEADER {
                let stream = MFCreateFile(
                    MF_ACCESSMODE_READ,
                    MF_OPENMODE_FAIL_IF_NOT_EXIST,
                    MF_FILEFLAGS_NONE,
                    url,
                )?;
                let stream = asf_stream(stream)?;
                let metadata: IMFAttributes = stream.cast()?;
                metadata.SetString(&MF_BYTESTREAM_CONTENT_TYPE, w!("video/x-ms-asf"))?;
                metadata.SetString(&MF_BYTESTREAM_ORIGIN_NAME, w!("stream.asf"))?;
                MFCreateSourceReaderFromByteStream(&stream, &attrs)
                    .map_err(|e| format!("open ASF: {e}"))?
            } else {
                MFCreateSourceReaderFromURL(url, &attrs).map_err(|e| format!("open movie: {e}"))?
            };
            let video = MFCreateMediaType()?;
            video.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader
                .SetCurrentMediaType(VIDEO, None, &video)
                .map_err(|e| format!("configure RGB32: {e}"))?;
            let video = reader
                .GetCurrentMediaType(VIDEO)
                .map_err(|e| format!("query video: {e}"))?;
            let size = video.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let width = (size >> 32) as u32;
            let height = size as u32;
            let sample_rate = match reader.GetNativeMediaType(AUDIO, 0) {
                Err(e) if e.code() == MF_E_INVALIDSTREAMNUMBER => 0,
                Err(e) => return Err(format!("query audio stream: {e}").into()),
                Ok(_) => {
                    let audio = MFCreateMediaType()?;
                    audio.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                    audio.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
                    audio.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                    reader
                        .SetCurrentMediaType(AUDIO, None, &audio)
                        .map_err(|e| format!("configure stereo float: {e}"))?;
                    let audio = reader
                        .GetCurrentMediaType(AUDIO)
                        .map_err(|e| format!("query audio: {e}"))?;
                    if audio.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? != 2 {
                        return Err("expected stereo audio".into());
                    }
                    audio.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?
                }
            };
            let format = Format {
                width,
                height,
                sample_rate,
            };
            format.frame_bytes()?;
            let stride = video
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|n| n as i32)
                .unwrap_or(-(width as i32) * 4);
            Ok((
                format,
                Self {
                    video: Track::default(),
                    audio: Track {
                        ended: sample_rate == 0,
                        ..Default::default()
                    },
                    reader,
                    stride,
                    cursor: 0,
                    seen: false,
                    _platform: platform,
                },
            ))
        }
    }
}

fn with_bytes<T>(sample: IMFSample, read: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0;
        buffer.Lock(&mut ptr, None, Some(&mut len))?;
        let result = if ptr.is_null() || len == 0 {
            Err("empty movie sample".into())
        } else {
            read(std::slice::from_raw_parts(ptr, len as usize))
        };
        buffer.Unlock()?;
        result
    }
}

fn rgba(bytes: &[u8], format: Format, stride: i32) -> Result<Vec<u8>> {
    let pitch = stride.unsigned_abs() as usize;
    let row = format.width as usize * 4;
    let height = format.height as usize;
    if pitch < row || bytes.len() < (height - 1) * pitch + row {
        return Err("invalid movie stride".into());
    }
    let mut pixels = vec![0; format.frame_bytes()?];
    for (y, output) in pixels.chunks_exact_mut(row).enumerate() {
        let start = if stride < 0 { height - 1 - y } else { y } * pitch;
        output.copy_from_slice(&bytes[start..start + row]);
        for pixel in output.as_chunks_mut::<4>().0 {
            let [b, g, r, _] = *pixel;
            *pixel = [r, g, b, 255];
        }
    }
    Ok(pixels)
}

impl Decoder for Reader {
    fn poll(&mut self, elapsed: f64, format: Format) -> Result<Output> {
        let mut out = Output::default();
        let mut latest = None;
        while let Some((_, sample)) = self.video.due(&self.reader, VIDEO, elapsed)? {
            latest = Some(sample);
        }
        if let Some(sample) = latest {
            out.frame = with_bytes(sample, |bytes| rgba(bytes, format, self.stride))?;
            self.seen = true;
        }
        if !self.seen && self.video.done(elapsed) {
            return Err("movie has no frames".into());
        }
        let rate = format.sample_rate as f64;
        self.cursor = self.cursor.max((elapsed * rate) as u64);
        while let Some((ts, sample)) = self.audio.due(&self.reader, AUDIO, elapsed + 0.1)? {
            let pcm = with_bytes(sample, stereo)?;
            let start = (ts * rate).round() as u64;
            let gap = start.saturating_sub(self.cursor) as usize;
            out.pcm.resize(out.pcm.len() + gap, [0.; 2]);
            out.pcm
                .extend(pcm.iter().skip(self.cursor.saturating_sub(start) as usize));
            self.cursor = self.cursor.max(start + pcm.len() as u64);
        }
        out.eof = self.video.done(elapsed)
            && self.audio.done(elapsed)
            && elapsed * rate >= self.cursor as f64;
        Ok(out)
    }
}

#[test]
fn renamed_asf_opens_by_header() -> Result<()> {
    use std::fs;
    let root = std::env::temp_dir()
        .canonicalize()?
        .join(format!("aoi-asf-{}", std::process::id()));
    fs::create_dir(&root)?;
    let path = root.join("clip.dat");
    // Three synthetic blue WMV2 frames, 64x48 at 5 fps, without audio.
    let mut bytes = *include_bytes!("../../tests/fixtures/blue.asf");
    for flagged in [false, true] {
        if flagged {
            bytes[23] |= 0x80;
            bytes[27] |= 0x80;
        }
        fs::write(&path, bytes)?;
        let mut movie = super::MovieSession::open(&root, "clip.dat", 1)?;
        assert_eq!((movie.format.width, movie.format.height), (64, 48));
        let frame = movie.poll(0.1)?.frame;
        assert_eq!(frame.len(), 64 * 48 * 4);
        assert!(frame[2] > 240 && frame[0] < 16 && frame[1] < 16);
        drop(movie);
        assert_eq!(fs::read(&path)?, bytes);
    }
    bytes[24] += 1;
    fs::write(&path, bytes)?;
    assert!(super::MovieSession::open(&root, "clip.dat", 1).is_err());
    fs::remove_file(path)?;
    fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn padded_and_inverted_rows() {
    let format = Format {
        width: 1,
        height: 2,
        sample_rate: 0,
    };
    let bytes = [3, 2, 1, 0, 0, 0, 0, 0, 6, 5, 4, 0];
    assert_eq!(
        rgba(&bytes, format, 8).unwrap(),
        [1, 2, 3, 255, 4, 5, 6, 255]
    );
    assert_eq!(
        rgba(&bytes, format, -8).unwrap(),
        [4, 5, 6, 255, 1, 2, 3, 255]
    );
    assert!(rgba(&bytes, format, 12).is_err());
}
