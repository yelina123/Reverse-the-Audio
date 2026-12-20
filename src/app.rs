//! egui 界面：状态管理、拖拽、文件选择、任务队列与结果展示。

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use eframe::egui;
use egui::Color32;

use crate::ffmpeg;
use crate::processor::{self, JobResult};

// 与原版一致的配色
const PAPER: Color32 = Color32::from_rgb(250, 250, 247);
const INK: Color32 = Color32::from_rgb(29, 42, 35);
const MUTED: Color32 = Color32::from_rgb(109, 124, 115);
const GREEN: Color32 = Color32::from_rgb(31, 111, 84);
const PALE: Color32 = Color32::from_rgb(237, 245, 241);
const PALE_HOT: Color32 = Color32::from_rgb(215, 235, 224);
const GREEN_DISABLED: Color32 = Color32::from_rgb(119, 150, 137);


const AUDIO_FILTER: &[&str] = &[
    "mp3", "wav", "flac", "m4a", "aac", "ogg", "oga", "opus", "wma", "aif", "aiff", "mp4",
    "mov", "m4v", "webm", "mka",
];

pub struct ReverseAudioApp {
    ffmpeg_path: Option<PathBuf>,
    status: String,
    status_color: Color32,
    last_output: Option<PathBuf>,
    busy: bool,
    queue: VecDeque<PathBuf>,
    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,
    cancel: Arc<AtomicBool>,
    startup_args: Vec<PathBuf>,
    startup_done: bool,
    dialog: Option<Dialog>,
    drop_hot: bool,
}

struct Dialog {
    title: String,
    body: String,
}

impl ReverseAudioApp {
    pub fn new(args: Vec<String>) -> Self {
        let (tx, rx) = mpsc::channel();
        let startup_args = args
            .into_iter()
            .map(|a| PathBuf::from(a.trim().trim_matches('"')))
            .filter(|p| p.is_file())
            .collect();
        Self {
            ffmpeg_path: ffmpeg::find_ffmpeg(),
            status: "把音频拖进来，或点上面的按钮".to_owned(),
            status_color: MUTED,
            last_output: None,
            busy: false,
            queue: VecDeque::new(),
            tx,
            rx,
            cancel: Arc::new(AtomicBool::new(false)),
            startup_args,
            startup_done: false,
            dialog: None,
            drop_hot: false,
        }
    }

    /// 处理启动参数（拖到 exe 图标上打开）与拖放进入窗口的文件。
    fn collect_incoming(&mut self, ctx: &egui::Context) -> Vec<PathBuf> {
        let mut files = Vec::new();
        if !self.startup_done {
            self.startup_done = true;
            files.append(&mut self.startup_args);
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        files.extend(dropped.into_iter().filter(|p| p.is_file()));
        files
    }

    fn enqueue(&mut self, path: PathBuf) {
        if self.busy {
            self.queue.push_back(path);
        } else {
            self.start_job(path);
        }
    }

    fn start_job(&mut self, input: PathBuf) {
        let ffmpeg = match self.ffmpeg_path.clone() {
            Some(p) => p,
            None => {
                self.dialog = Some(Dialog {
                    title: "倒放一下".to_owned(),
                    body: "没找到 ffmpeg。\n\n把 ffmpeg.exe 放到本程序旁边，或设置 FFMPEG_PATH 环境变量后再试。".to_owned(),
                });
                return;
            }
        };

        self.busy = true;
        self.status_color = MUTED;
        self.status = format!(
            "正在倒放：{}",
            input.file_name().and_then(|n| n.to_str()).unwrap_or("")
        );
        ffmpeg::diag(&format!("job start input={}", input.display()));

        let tx = self.tx.clone();
        let cancel = Arc::clone(&self.cancel);
        std::thread::spawn(move || {
            processor::run_job(input, ffmpeg, cancel, tx);
        });
    }

    fn handle_results(&mut self) {
        while let Ok(result) = self.rx.try_recv() {
            self.busy = false;
            match result.output {
                Some(output) => {
                    self.last_output = Some(output.clone());
                    self.status_color = GREEN;
                    let name = output
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("");
                    if result.used_fallback {
                        self.status = format!("另存好了：{}", name);
                        self.dialog = Some(Dialog {
                            title: "倒放一下".to_owned(),
                            body: format!(
                                "原文件夹不能写入，已经另存到：\n\n{}\n\n点“打开文件夹”可以直接找到它。",
                                output.display()
                            ),
                        });
                    } else {
                        self.status = format!("倒好了：{}", name);
                    }
                }
                None => {
                    self.status = "没倒成功，再试一次吧".to_owned();
                    self.status_color = MUTED;
                    let detail = result.error.unwrap_or_else(|| "未知错误".to_owned());
                    let detail = if detail.chars().count() > 400 {
                        format!("{}…", detail.chars().take(400).collect::<String>())
                    } else {
                        detail
                    };
                    self.dialog = Some(Dialog {
                        title: "倒放一下".to_owned(),
                        body: format!("倒放失败。\n\n{}", detail),
                    });
                }
            }
        }

        // 处理完一个，自动开始队列里的下一个
        if !self.busy {
            if let Some(next) = self.queue.pop_front() {
                self.start_job(next);
            }
        }
    }

    fn open_folder(&self) {
        if let Some(path) = &self.last_output {
            if !path.is_file() {
                return;
            }
            let _ = opener::reveal(path);
        }
    }

    fn choose_files(&mut self) {
        if self.busy {
            return;
        }
        let picked = rfd::FileDialog::new()
            .set_title("选一个音频")
            .add_filter("音频文件", AUDIO_FILTER)
            .add_filter("所有文件", &["*"])
            .pick_files();
        if let Some(files) = picked {
            for file in files {
                self.enqueue(file);
            }
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        // 自定义窗口背景色
        egui::Frame::new().fill(PAPER).show(ui, |ui| {
            ui.add_space(19.0);

            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.label(
                    egui::RichText::new("倒放一下")
                        .size(28.0)
                        .color(INK)
                        .strong(),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(27.0);
                ui.label(
                    egui::RichText::new("音频进来，倒着出去。")
                        .size(12.0)
                        .color(MUTED),
                );
            });

            ui.add_space(22.0);

            // 拖放区（可点击选择文件）
            let zone_width = ui.available_width() - 48.0;
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(zone_width, 94.0),
                egui::Sense::click(),
            );
            let hovered = response.hovered() || self.drop_hot;
            let bg = if hovered { PALE_HOT } else { PALE };
            ui.painter().rect_filled(rect, 4.0, bg);
            let center_x = rect.center().x;
            ui.painter().text(
                egui::pos2(center_x, rect.top() + 36.0),
                egui::Align2::CENTER_CENTER,
                if self.busy { "正在倒放…" } else { "把音频拖到这里" },
                egui::FontId::proportional(17.0),
                GREEN,
            );
            ui.painter().text(
                egui::pos2(center_x, rect.top() + 66.0),
                egui::Align2::CENTER_CENTER,
                "也可以点一下 · MP3 / WAV / FLAC / M4A / OGG",
                egui::FontId::proportional(11.0),
                MUTED,
            );
            if response.clicked() && !self.busy {
                self.choose_files();
            }

            ui.add_space(14.0);

            // 选择音频按钮
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                let btn = egui::Button::new(
                    egui::RichText::new(if self.busy { "处理中…" } else { "选择音频" })
                        .size(14.0)
                        .color(Color32::WHITE)
                        .strong(),
                )
                .fill(if self.busy { GREEN_DISABLED } else { GREEN })
                .stroke(egui::Stroke::NONE)
                .min_size(egui::vec2(zone_width, 43.0));
                if ui.add_enabled(!self.busy, btn).clicked() {
                    self.choose_files();
                }
            });

            ui.add_space(10.0);

            // 状态 + 打开文件夹
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.label(egui::RichText::new(&self.status).size(11.0).color(self.status_color));
                ui.add_space(6.0);
                if self.last_output.is_some() {
                    let link = ui.add(egui::Link::new("打开文件夹"));
                    if link.clicked() {
                        self.open_folder();
                    }
                }
            });
        });

        // 模态提示框
        let ctx = ui.ctx().clone();
        if let Some(dialog) = self.dialog.take() {
            let mut open = true;
            let mut close = false;
            egui::Window::new(&dialog.title)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(&ctx, |ui| {
                    ui.set_max_width(340.0);
                    ui.label(&dialog.body);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("确定").clicked() {
                            close = true;
                        }
                    });
                });
            if !open || close {
                // 已关闭
            } else {
                self.dialog = Some(dialog);
            }
        }
    }
}

impl eframe::App for ReverseAudioApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let incoming = self.collect_incoming(ctx);
        for file in incoming {
            self.enqueue(file);
        }

        // 检测文件拖拽悬停（高亮拖放区）
        self.drop_hot = ctx.input(|i| !i.raw.hovered_files.is_empty());

        self.handle_results();

        // 处理中持续重绘，保证状态及时刷新
        if self.busy {
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        ffmpeg::diag("app exit, cancel requested");
    }
}
