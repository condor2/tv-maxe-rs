//! "Save as…" for recordings: puts the pictures and the sound of a recording
//! in an MP4 or MKV file, without re-encoding, using the `ffmpeg` program.
//!
//! Recordings themselves are always MPEG-TS, which survives an interrupted
//! recording; an unfinished MP4 cannot be opened.

use gtk::{gio, glib};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tvmaxe_core::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Mp4,
    Mkv,
}

impl Format {
    pub const ALL: [Format; 2] = [Format::Mp4, Format::Mkv];

    pub fn extension(self) -> &'static str {
        match self {
            Format::Mp4 => "mp4",
            Format::Mkv => "mkv",
        }
    }

    pub fn from_extension(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.extension() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Mp4 => tr("MP4 (plays almost anywhere)"),
            Format::Mkv => tr("MKV (if MP4 does not work)"),
        }
    }

    /// `path` with the extension of this format, added if it is missing.
    pub fn with_extension(self, path: &Path) -> PathBuf {
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(self.extension()))
        {
            return path.to_path_buf();
        }
        let mut name = path.as_os_str().to_owned();
        name.push(".");
        name.push(self.extension());
        name.into()
    }
}

/// A running `ffmpeg`. The result is written next to the destination under a
/// temporary name, so an unfinished file never looks like a good one.
#[derive(Clone)]
pub struct Export {
    process: gio::Subprocess,
    /// The list of parts for ffmpeg's standard input, if there are several.
    parts: Option<String>,
    temporary: PathBuf,
    dest: PathBuf,
}

impl Export {
    pub fn start(files: &[String], dest: &Path, format: Format) -> Result<Self, String> {
        if glib::find_program_in_path("ffmpeg").is_none() {
            return Err(tr("the ffmpeg program is not installed").to_string());
        }
        let files: Vec<&String> = files.iter().filter(|f| Path::new(f).exists()).collect();
        let parts = match files.as_slice() {
            [] => return Err(tr("the recorded files are missing").to_string()),
            [_] => None,
            several => Some(concat_list(several)),
        };
        let mut temporary = dest.as_os_str().to_owned();
        temporary.push(".part");
        let temporary = PathBuf::from(temporary);

        let mut args: Vec<OsString> = ["ffmpeg", "-v", "error", "-y"].map(Into::into).into();
        if parts.is_some() {
            let list = ["-protocol_whitelist", "file,pipe", "-f", "concat"];
            args.extend(list.map(Into::into));
            args.extend(["-safe", "0", "-i", "pipe:0"].map(Into::into));
        } else {
            args.extend(["-nostdin", "-i"].map(Into::into));
            args.push(files[0].into());
        }
        // Teletext and data streams do not fit in these files.
        args.extend(["-map", "0:v?", "-map", "0:a?", "-c", "copy"].map(Into::into));
        let muxer: &[&str] = match format {
            Format::Mp4 => &["-movflags", "+faststart", "-f", "mp4"],
            Format::Mkv => &["-f", "matroska"],
        };
        args.extend(muxer.iter().map(Into::into));
        args.push(temporary.clone().into());
        let args: Vec<&std::ffi::OsStr> = args.iter().map(OsString::as_os_str).collect();

        let mut flags = gio::SubprocessFlags::STDERR_PIPE | gio::SubprocessFlags::STDOUT_SILENCE;
        if parts.is_some() {
            flags |= gio::SubprocessFlags::STDIN_PIPE;
        }
        let process = gio::Subprocess::newv(&args, flags).map_err(|e| e.to_string())?;
        Ok(Self {
            process,
            parts,
            temporary,
            dest: dest.to_path_buf(),
        })
    }

    /// Waits for the end; the destination exists only after a success.
    pub async fn finish(self) -> Result<(), String> {
        let output = self.process.communicate_utf8_future(self.parts.clone());
        let result = match output.await {
            Ok(_) if self.process.is_successful() => {
                std::fs::rename(&self.temporary, &self.dest).map_err(|e| e.to_string())
            }
            Ok((_, stderr)) => Err(reason(stderr.as_deref().unwrap_or_default())),
            Err(e) => Err(e.to_string()),
        };
        if result.is_err() {
            let _ = std::fs::remove_file(&self.temporary);
        }
        result
    }

    /// Gives up (the application is closing).
    pub fn cancel(&self) {
        self.process.force_exit();
        let _ = std::fs::remove_file(&self.temporary);
    }
}

/// ffmpeg's first message says what went wrong, the next ones only that it
/// gave up. "[in#0 @ 0x55…] Impossible to open…" → without the prefix.
fn reason(stderr: &str) -> String {
    let line = stderr.lines().find(|l| !l.trim().is_empty());
    let line = line.unwrap_or("ffmpeg").trim();
    match line.strip_prefix('[').and_then(|l| l.split_once("] ")) {
        Some((_, text)) => text.to_string(),
        None => line.to_string(),
    }
}

/// The input of ffmpeg's `concat` demuxer. Without `file:`, the names would be
/// taken as relative to the pipe the list comes from.
fn concat_list(files: &[&String]) -> String {
    files
        .iter()
        .map(|f| format!("file 'file:{}'\n", f.replace('\'', r"'\''")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn extension() {
        let with = |f: Format, p: &str| f.with_extension(Path::new(p)).display().to_string();
        assert_eq!(with(Format::Mp4, "/v/film"), "/v/film.mp4");
        assert_eq!(with(Format::Mp4, "/v/film.MP4"), "/v/film.MP4");
        // A dot in the name is not an extension to replace.
        assert_eq!(with(Format::Mkv, "/v/News 20.30"), "/v/News 20.30.mkv");
    }

    #[test]
    fn names_in_the_list_of_parts() {
        let files = ["/v/a.ts".to_string(), "/v/it's (2).ts".to_string()];
        let files: Vec<&String> = files.iter().collect();
        assert_eq!(
            concat_list(&files),
            "file 'file:/v/a.ts'\nfile 'file:/v/it'\\''s (2).ts'\n"
        );
    }

    #[test]
    fn reason_of_a_failure() {
        assert_eq!(
            reason("\n[in#0 @ 0x55ce] Impossible to open 'a'\nError opening input\n"),
            "Impossible to open 'a'"
        );
        assert_eq!(reason("No space left on device"), "No space left on device");
        assert_eq!(reason(""), "ffmpeg");
    }

    fn save(files: &[String], dest: &Path, format: Format) -> Result<(), String> {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(async { Export::start(files, dest, format)?.finish().await })
            })
            .unwrap()
    }

    #[test]
    fn saves_without_reencoding_and_joins_the_parts() {
        let dir = std::env::temp_dir().join(format!("tvmaxe-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let part = |name: &str| dir.join(name).to_string_lossy().into_owned();
        let files = [part("it's 1.ts"), part("it's 1 (2).ts")];
        for f in &files {
            let made = Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg("testsrc=size=320x240:rate=25:duration=4")
                .args(["-f", "lavfi", "-i", "sine=duration=4"])
                .args(["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"])
                .arg(f)
                .status();
            if !made.is_ok_and(|s| s.success()) {
                assert!(std::env::var_os("CI").is_none(), "ffmpeg is required in CI");
                println!("ffmpeg not found: skipped");
                return;
            }
        }
        let probe = |p: &Path| {
            let out = Command::new("ffprobe")
                .args(["-v", "error", "-of", "csv=p=0"])
                .args(["-show_entries", "stream=codec_name:format=duration"])
                .arg(p)
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        for format in Format::ALL {
            for (count, seconds) in [(1, 4.0), (2, 8.0)] {
                let dest = dir.join(format!("{count}.{}", format.extension()));
                save(&files[..count], &dest, format).unwrap();
                let info = probe(&dest);
                let mut lines = info.lines();
                assert_eq!(lines.next(), Some("h264"), "{info}");
                assert_eq!(lines.next(), Some("aac"), "{info}");
                let duration: f64 = lines.next().unwrap().parse().unwrap();
                assert!((duration - seconds).abs() < 0.5, "{duration} s");
            }
        }

        // Failures leave nothing behind.
        let bad = part("bad.ts");
        std::fs::write(&bad, "not a video").unwrap();
        let dest = dir.join("bad.mp4");
        assert!(save(&[bad], &dest, Format::Mp4).is_err());
        assert!(save(&[part("missing.ts")], &dest, Format::Mp4).is_err());
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".part") || n == "bad.mp4")
            .collect();
        assert!(left.is_empty(), "left behind: {left:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
