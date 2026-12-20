//! 业务逻辑：输出规格映射、路径处理、任务执行与暂存回退。

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::Arc;

use crate::ffmpeg;

/// 后台任务向 UI 回传的结果。
pub struct JobResult {
    pub output: Option<PathBuf>,
    pub error: Option<String>,
    pub used_fallback: bool,
}

/// 根据扩展名决定输出编码参数与输出格式。
struct OutputSpec {
    ext: &'static str,
    codec_args: &'static [&'static str],
}

fn output_spec(ext: &str) -> OutputSpec {
    match ext.to_ascii_lowercase().as_str() {
        ".mp3" => OutputSpec {
            ext: ".mp3",
            codec_args: &["-c:a", "libmp3lame", "-q:a", "2", "-id3v2_version", "3"],
        },
        ".flac" => OutputSpec {
            ext: ".flac",
            codec_args: &["-c:a", "flac"],
        },
        ".m4a" | ".aac" | ".mp4" | ".m4v" | ".mov" => OutputSpec {
            ext: ".m4a",
            codec_args: &["-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"],
        },
        ".ogg" | ".oga" => OutputSpec {
            ext: ".ogg",
            codec_args: &["-c:a", "libvorbis", "-q:a", "6"],
        },
        ".opus" => OutputSpec {
            ext: ".opus",
            codec_args: &["-c:a", "libopus", "-b:a", "160k"],
        },
        ".wma" => OutputSpec {
            ext: ".wma",
            codec_args: &["-c:a", "wmav2", "-b:a", "192k"],
        },
        ".aif" | ".aiff" => OutputSpec {
            ext: ".aiff",
            codec_args: &["-c:a", "pcm_s16be"],
        },
        _ => OutputSpec {
            ext: ".wav",
            codec_args: &["-c:a", "pcm_s16le"],
        },
    }
}

/// 生成不覆盖已有文件的输出路径（重名时加 _2、_3…）。
fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let candidate = dir.join(format!("{}{}", stem, ext));
    if !candidate.exists() {
        return candidate;
    }
    let mut n = 2;
    loop {
        let candidate = dir.join(format!("{}_{}{}", stem, n, ext));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

fn is_output_permission_error(error: &str) -> bool {
    let text = error.to_lowercase();
    // 核心判据是「权限被拒绝」；ffmpeg 不同版本/平台措辞略有差异，
    // 只要出现权限类关键词，且上下文与输出文件相关（或直接拒绝），就视为不可写。
    let permission = text.contains("permission denied")
        || text.contains("access is denied")
        || text.contains("read-only file system")
        || text.contains("operation not permitted");
    if !permission {
        return false;
    }
    // 输出相关上下文，或没有明显的输入侧错误关键词
    let output_related = text.contains("output")
        || text.contains("open")
        || text.contains("cannot write")
        || !text.contains("input");
    output_related
}

/// 暂存目录（原文件夹不可写时的回退位置）。
fn staging_directories() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.join("输出"));
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("ReverseAudio").join("输出"));
    }
    dirs.push(std::env::temp_dir().join("ReverseAudio"));
    dirs
}

/// 把暂存文件放回目标目录：先 move，失败则 copy。
fn try_place_in_folder(staged: &Path, dest: &Path) -> bool {
    if std::fs::rename(staged, dest).is_ok() {
        return true;
    }
    if std::fs::copy(staged, dest).is_ok() {
        let _ = std::fs::remove_file(staged);
        return true;
    }
    let _ = std::fs::remove_file(dest);
    false
}

fn try_delete(path: &Path) {
    if path.is_file() {
        let _ = std::fs::remove_file(path);
    }
}

/// 在后台线程执行一个倒放任务，完成后把结果通过 channel 发回。
pub fn run_job(
    input: PathBuf,
    ffmpeg: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: Sender<JobResult>,
) {
    let mut result = JobResult {
        output: None,
        error: None,
        used_fallback: false,
    };

    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_owned();
    let spec = output_spec(&ext);
    let dir = input.parent().unwrap_or_else(|| Path::new("."));
    let stem = format!(
        "{}_倒放",
        input.file_stem().and_then(|s| s.to_str()).unwrap_or("audio")
    );

    let direct_output = unique_path(dir, &stem, spec.ext);
    match ffmpeg::reverse(&ffmpeg, &input, &direct_output, spec.codec_args, &cancel) {
        Ok(()) => {
            result.output = Some(direct_output);
        }
        Err(error) => {
            result.error = Some(error.clone());
            try_delete(&direct_output);
            if !cancel.load(std::sync::atomic::Ordering::SeqCst)
                && is_output_permission_error(&error)
            {
                for stage_dir in staging_directories() {
                    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    let staged = match std::fs::create_dir_all(&stage_dir) {
                        Ok(_) => unique_path(&stage_dir, &stem, spec.ext),
                        Err(e) => {
                            result.error = Some(e.to_string());
                            continue;
                        }
                    };
                    match ffmpeg::reverse(&ffmpeg, &input, &staged, spec.codec_args, &cancel) {
                        Ok(()) => {
                            let destination = unique_path(dir, &stem, spec.ext);
                            if try_place_in_folder(&staged, &destination) {
                                result.output = Some(destination);
                            } else {
                                result.output = Some(staged);
                                result.used_fallback = true;
                            }
                            result.error = None;
                            break;
                        }
                        Err(stage_error) => {
                            result.error = Some(stage_error);
                            try_delete(&staged);
                        }
                    }
                }
            }
        }
    }

    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        result.output = None;
        result.error = Some("已取消".to_owned());
    }

    let _ = tx.send(result);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_output_spec() {
        assert_eq!(output_spec(".MP3").ext, ".mp3");
        assert_eq!(output_spec(".mp4").ext, ".m4a");
        assert_eq!(output_spec(".mov").ext, ".m4a");
        assert_eq!(output_spec(".xyz").ext, ".wav");
        assert_eq!(output_spec("").ext, ".wav");
    }

    #[test]
    fn test_unique_path() {
        let dir = std::env::temp_dir().join("reverse_audio_test_unique");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::remove_file(dir.join("a_倒放.wav"));
        let _ = std::fs::remove_file(dir.join("a_倒放_2.wav"));
        let p1 = unique_path(&dir, "a_倒放", ".wav");
        assert_eq!(p1, dir.join("a_倒放.wav"));
        std::fs::write(&p1, b"x").unwrap();
        let p2 = unique_path(&dir, "a_倒放", ".wav");
        assert_eq!(p2, dir.join("a_倒放_2.wav"));
        std::fs::write(&p2, b"x").unwrap();
        let p3 = unique_path(&dir, "a_倒放", ".wav");
        assert_eq!(p3, dir.join("a_倒放_3.wav"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_permission_error() {
        assert!(is_output_permission_error("Failed to open output file: Permission denied"));
        assert!(is_output_permission_error("Error opening output file: permission denied"));
        assert!(!is_output_permission_error("Invalid data found when processing input"));
    }
}
