use std::path::Path;
use std::time::Duration;

use windows::core::{Result, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

const FPS: u64 = 30;
const BITS_PER_PIXEL: f32 = 0.15;

pub struct Writer {
    sink: IMFSinkWriter,
    width: u32,
    height: u32,
}

fn ticks(t: Duration) -> i64 {
    (t.as_nanos() / 100) as i64
}

fn media_type(format: windows::core::GUID, width: u32, height: u32) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &format)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, (width as u64) << 32 | height as u64)?;
        t.SetUINT64(&MF_MT_FRAME_RATE, FPS << 32 | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
        Ok(t)
    }
}

impl Writer {
    pub fn new(path: &Path, width: u32, height: u32) -> std::result::Result<Writer, String> {
        Writer::open(path, width, height).map_err(|e| e.to_string())
    }

    fn open(path: &Path, width: u32, height: u32) -> Result<Writer> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1)?;
            let attributes = attributes.expect("created above");
            attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            let sink = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, &attributes)?;
            let output = media_type(MFVideoFormat_H264, width, height)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, (width as f32 * height as f32 * FPS as f32 * BITS_PER_PIXEL) as u32)?;
            let stream = sink.AddStream(&output)?;
            let input = media_type(MFVideoFormat_RGB32, width, height)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
            sink.SetInputMediaType(stream, &input, None)?;
            sink.BeginWriting()?;
            Ok(Writer { sink, width, height })
        }
    }

    pub fn frame(&mut self, at: Duration, image: &image::RgbaImage) -> std::result::Result<(), String> {
        self.sample(at, image).map_err(|e| e.to_string())
    }

    fn sample(&mut self, at: Duration, image: &image::RgbaImage) -> Result<()> {
        let bytes = self.width as usize * self.height as usize * 4;
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes as u32)?;
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            let out = std::slice::from_raw_parts_mut(data, bytes);
            let row = self.width as usize * 4;
            for (to, from) in out.chunks_exact_mut(row).zip(image.as_raw().chunks_exact(image.width() as usize * 4)) {
                for (o, i) in to.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
                    o.copy_from_slice(&[i[2], i[1], i[0], 255]);
                }
            }
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(ticks(at))?;
            sample.SetSampleDuration(ticks(Duration::from_secs(1)) / FPS as i64)?;
            self.sink.WriteSample(0, &sample)
        }
    }

    pub fn finish(self) -> std::result::Result<(), String> {
        unsafe { self.sink.Finalize() }.map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_become_an_mp4() {
        let path = std::env::temp_dir().join(format!("urban-life-video-{}.mp4", std::process::id()));
        let mut w = Writer::new(&path, 320, 240).unwrap();
        for i in 0..10u32 {
            w.frame(Duration::from_millis(i as u64 * 40), &image::RgbaImage::from_pixel(321, 240, image::Rgba([200, i as u8 * 20, 10, 255]))).unwrap();
        }
        w.finish().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(bytes.windows(4).any(|b| b == b"moov"));
    }
}
