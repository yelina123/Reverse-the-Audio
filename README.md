# 倒放一下（Rust 版）

[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red.svg)](https://github.com/the-shop/mitnc/blob/main/LICENSE)

> 音频进来，倒着出去。

一个把音频**倒放**的桌面小工具：把文件拖进窗口，一两秒后在同目录生成「原文件名_倒放」文件。基于 [ffmpeg](https://ffmpeg.org/) 的 `areverse` 滤镜，用 Rust + [egui](https://github.com/emilk/egui) 编写。

这是原 C# 单文件版本的 Rust 重写版，在保留功能的基础上做了这些改进：

- 用 `std::process::Command` 的参数数组传递，去掉了原版手工转义命令行的 `Quote` 函数，彻底避免中文/空格路径的转义边界问题。
- 支持**一次拖入多个文件**自动排队处理；原版只取拖入的第一个文件。
- 移除了原版硬编码的个人机器绝对路径。
- 拖拽悬停高亮、处理中持续重绘，状态反馈更及时。
- 窗口关闭时主动取消正在运行的 ffmpeg 进程，不会残留后台进程。
- 规范的项目结构、可复现的构建（Cargo）、中英文文档与 MIT 许可证。

## 功能

- 支持 MP3、WAV、FLAC、M4A、AAC、OGG、OPUS、WMA、AIFF 等常见音频。
- 视频文件（MP4/MOV/M4V/WebM 等）会**只提取并倒放其中的音轨**，输出为 M4A。
- 原文件不会被修改；输出文件重名时自动加 `_2`、`_3` 后缀，不覆盖已有文件。
- 原目录不可写时（例如被系统或安全软件拦截），先写到「输出」暂存目录，再尝试放回原目录；仍失败则留在暂存目录并提示完整路径。
- 输出完成后点「打开文件夹」可在文件管理器中直接选中生成的文件。

## 用法

1. 双击程序打开窗口。
2. 把音频文件拖进窗口（或直接拖到 exe 图标上启动），也可以点「选择音频」。可一次选多个文件。
3. 等待处理完成，同目录生成「原文件名_倒放」文件。
4. 点右下角「打开文件夹」查看结果。

### 依赖：ffmpeg

程序需要 `ffmpeg` 可执行文件，按以下顺序查找：

1. 环境变量 `FFMPEG_PATH` 指定的完整路径；
2. 程序所在目录里的 `ffmpeg.exe`（Windows）/ `ffmpeg`（其他平台）；
3. 程序目录以及向上最多 6 层里的 `_tools\ffmpeg\...\bin\ffmpeg.exe`；
4. 系统 `PATH`。

> Windows 用户可从 [ffmpeg.org](https://ffmpeg.org/download.html) 或 [gyan.dev](https://www.gyan.dev/ffmpeg/builds/) 下载 essentials 构建，把 `ffmpeg.exe` 放到程序旁边即可。

> 提示：`areverse` 滤镜会把整段音频读入内存，特别长的音频（如几小时的录音）可能需要更多内存和时间。

## 构建

需要 Rust 工具链（rustc / cargo，建议 1.85+）：

```bash
cargo build --release
```

产物在 `target/release/reverse-audio`（Windows 下为 `reverse-audio.exe`）。

开发调试：

```bash
cargo run
```

## 诊断日志（可选）

设置环境变量 `REVERSE_AUDIO_LOG` 为一个文件路径，程序会把关键步骤（ffmpeg 参数、退出码、输出路径等）追加写入该文件，便于排查问题。

## 项目结构

```
.
├── Cargo.toml
├── src/
│   ├── main.rs        # 入口、窗口配置、中文字体加载
│   ├── app.rs         # egui 界面、状态管理、拖拽、任务队列
│   ├── ffmpeg.rs      # ffmpeg 查找与倒放执行
│   └── processor.rs   # 输出规格、路径处理、暂存回退、后台任务
├── LICENSE
└── README.md
```

## 许可证

[MIT](LICENSE)
