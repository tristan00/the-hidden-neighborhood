use crate::net::HttpClient;
use sha2::{Digest, Sha512};
use std::{io::Read, path::PathBuf, process::{Command, Stdio}, sync::atomic::{AtomicU64, Ordering}};

const ARCHIVE: &str = "https://registry.npmjs.org/ecw2tiff/-/ecw2tiff-0.2.0.tgz";
const DIGEST: &str = "53dde209e4a4609738f1a9c14b47bc28c761b486cc00bf59497bd18c8a3c731cde1626c20adc21ee0266f05304249420332b6ad0c0ef5a29d4aeecfb8328b564";
static SEQ: AtomicU64 = AtomicU64::new(0);

fn scratch_dir() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("urban-life-ecw-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn executable(http: &HttpClient) -> Result<PathBuf, String> {
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "win32-x64.exe",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "x86_64") => "darwin-x64",
        ("macos", "aarch64") => "darwin-arm64",
        _ => return Err("ECW decoder unsupported platform".into()),
    };
    let name = format!("ecw2tiff-{platform}");
    let tool_dir = crate::data_dir().join("tools").join("ecw2tiff-0.2.0");
    let path = tool_dir.join(&name);
    if path.is_file() {
        return Ok(path);
    }
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = LOCK.lock().unwrap();
    if path.is_file() {
        return Ok(path);
    }
    let compressed = http.get_retry(ARCHIVE, 60, 2)?;
    if format!("{:x}", Sha512::digest(&compressed)) != DIGEST { return Err("ECW decoder package checksum mismatch".into()); }
    let target = format!("package/bin/{name}");
    let mut archive = Vec::new();
    flate2::read::GzDecoder::new(compressed.as_slice()).take(16 * 1024 * 1024).read_to_end(&mut archive).map_err(|e| e.to_string())?;
    let mut i = 0;
    while let Some(header) = archive.get(i..i + 512) {
        if header.iter().all(|b| *b == 0) { break; }
        let field = |a, b| std::str::from_utf8(&header[a..b]).map(|s| s.trim_matches(['\0', ' '])).map_err(|e| e.to_string());
        let size = usize::from_str_radix(field(124, 136)?, 8).map_err(|e| e.to_string())?;
        let bytes = archive.get(i + 512..i + 512 + size).ok_or("truncated ECW decoder package")?;
        if field(0, 100)? == target && matches!(header[156], 0 | b'0') {
            std::fs::create_dir_all(&tool_dir).map_err(|e| e.to_string())?;
            let tmp = path.with_extension(format!("part.{}.{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
            std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
            if let Err(e) = std::fs::rename(&tmp, &path) {
                let _ = std::fs::remove_file(&tmp);
                if !path.is_file() {
                    return Err(e.to_string());
                }
            }
            return Ok(path);
        }
        i += 512 + size.div_ceil(512) * 512;
    }
    Err("ECW decoder executable missing from pinned package".into())
}

pub struct Reader {
    dir: Option<PathBuf>,
    tool: PathBuf,
    path: PathBuf,
    pub width: usize,
    pub height: usize,
    pub origin: (f64, f64),
    pub cell: (f64, f64),
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(dir) = &self.dir { let _ = std::fs::remove_dir_all(dir); }
    }
}

impl Reader {
    pub fn open_bytes(http: &HttpClient, bytes: &[u8]) -> Result<Self, String> {
        let dir = scratch_dir()?;
        let path = dir.join("tile.ecw");
        let run = || -> Result<Self, String> {
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
            let tool = executable(http)?;
            let out = Command::new(&tool).arg("--info").arg(&path).output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err("ECW decoder could not read image header".into());
            }
            Self::parse(Some(dir.clone()), tool, path.clone(), &String::from_utf8_lossy(&out.stdout))
        };
        run().map_err(|e| {
            let _ = std::fs::remove_dir_all(&dir);
            e
        })
    }

    fn parse(dir: Option<PathBuf>, tool: PathBuf, path: PathBuf, text: &str) -> Result<Self, String> {
        let field = |label: &str| text.lines().find_map(|l| l.strip_prefix(label).map(str::trim)).ok_or_else(|| format!("ECW missing {label}"));
        let numbers = |label| -> Result<Vec<f64>, String> { Ok(field(label)?.split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-').filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect()) };
        if field("Projection:")? != "EPSG:27700" && !(field("Projection:")? == "TMOSGB" && field("Datum:")? == "OSGB36") { return Err("EA ECW projection is not British National Grid".into()); }
        let (size, origin, cell) = (numbers("Size:")?, numbers("Origin:")?, numbers("Cell size:")?);
        if size.len() != 2 || origin.len() != 2 || cell.len() < 2 || size.iter().any(|v| *v < 1.0 || *v > 100000.0) || cell[0] <= 0.0 || cell[1] >= 0.0 { return Err("invalid EA ECW geometry".into()); }
        Ok(Self { dir, tool, path, width: size[0] as usize, height: size[1] as usize, origin: (origin[0], origin[1]), cell: (cell[0], cell[1]) })
    }

    pub fn crop(&self, region: [usize; 4], scale: usize) -> Result<Vec<u8>, String> {
        let temporary = self.path.with_extension(format!("crop.{}.tif", SEQ.fetch_add(1, Ordering::Relaxed)));
        let mut child = Command::new(&self.tool).args(["--threads", "1", "--compress", "none", "--scale", &scale.to_string(), "--region", &region.iter().map(usize::to_string).collect::<Vec<_>>().join(",")]).arg(&self.path).arg(&temporary).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let started = std::time::Instant::now();
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                if !status.success() {
                    let _ = std::fs::remove_file(&temporary);
                    return Err("ECW crop decoder failed".into());
                }
                return std::fs::read(&temporary).map_err(|e| e.to_string()).inspect(|_| { let _ = std::fs::remove_file(&temporary); });
            }
            if started.elapsed().as_secs() >= 30 {
                let _ = child.kill(); let _ = child.wait(); let _ = std::fs::remove_file(&temporary);
                return Err("ECW crop decoder exceeded 30 seconds".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_requires_national_grid_and_valid_pixel_axes() {
        let text = "Size: 5000 x 5000\nOrigin: 567000, 341000\nCell size: 0.2 x -0.2 (units 1)\nProjection: EPSG:27700\n";
        let r = Reader::parse(None, PathBuf::new(), PathBuf::new(), text).unwrap();
        assert_eq!((r.width, r.height, r.origin, r.cell), (5000, 5000, (567000.0, 341000.0), (0.2, -0.2)));
        assert!(Reader::parse(None, PathBuf::new(), PathBuf::new(), &text.replace("27700", "4326")).is_err());
        assert!(Reader::parse(None, PathBuf::new(), PathBuf::new(), &text.replace("-0.2", "0.2")).is_err());
        assert!(Reader::parse(None, PathBuf::new(), PathBuf::new(), &text.replace("Projection: EPSG:27700", "Projection: TMOSGB\nDatum: OSGB36")).is_ok());
    }
}
