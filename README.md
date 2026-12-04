<div align="center">

# pot-rust

**一个用 Rust + egui 重写的跨平台翻译与文字识别工具**

划词翻译 · 截图 OCR · 插件服务 · 本地调用接口 · 托盘常驻

</div>

---

> **本项目为纯 AI Agent 作品。**
> 全部源代码、文档、测试与构建说明均由 AI Agent 生成与维护，无人工编码。
> 本仓库以 pot-app/pot-desktop 的修改版形式发布，遵循 GPL-3.0-only。

## 简介

pot-rust 是 Pot 的 Rust 重写版：保留原版的紧凑翻译窗口、并列服务卡片、历史记录、截图 OCR、托盘图标与本地调用服务，界面与设置项按原版布局重新实现，不依赖 Electron。

- 设置窗口与翻译窗口相互独立：启动程序或再次点击图标只打开设置，关闭任一窗口都不会结束另一个。
- 翻译窗口无边框、可按边角缩放；失去焦点 100 ms 后自动隐藏，点击窗口外的任意位置同样会隐藏。
- 快捷键采用外部调用本地 HTTP 服务的方式，任何桌面环境的快捷键都能驱动。

## 特性

- **划词翻译**：Wayland PRIMARY → X11 PRIMARY → 模拟 Ctrl+C 读取剪贴板，顺序与原版一致，并补上 Linux 下的兜底路径。
- **截图翻译 / OCR**：Wayland 使用 `grim` + `slurp`，X11 使用 `maim` / `scrot` / `gnome-screenshot`，识别使用系统 `tesseract`。
- **多服务并列**：MyMemory、Google、Bing、本地词典，以及任意已安装的 `.potext` 插件。
- **插件系统**：与原版相同的插件格式与目录，插件运行在 QuickJS 沙箱中，接口保持一致。
- **托盘常驻**：输入翻译、剪贴板监听、自动复制、OCR 识别、OCR 翻译、设置、查看日志、重启、退出。
- **本地调用接口**：默认监听 `127.0.0.1:60828`，可用 `curl` 或桌面快捷键触发。
- **备份与恢复**：设置与历史可打包为 zip，支持一键恢复。
- **单实例**：再次启动只会唤起已运行的实例，不会产生第二个托盘图标。

## 运行

```sh
cargo build --release
./target/release/pot_translate
```

Windows：

```sh
cargo build --release
target\release\pot_translate.exe
```

Linux 下窗口默认使用 Mesa 软件渲染，避免游戏占用 GPU 时无法创建第二个窗口；设置 `POT_HARDWARE_GL=1` 使用驱动自带的 GL，设置 `POT_WGPU=1` 切换到 wgpu 渲染。

## 命令行选项

```sh
pot_translate --hidden               # 只驻留托盘，不显示窗口（用于开机自启）
pot_translate --translate "text"     # 在终端里翻译
pot_translate --selection            # 打印当前选中的文本及其读取方式
pot_translate --selection --copy     # 同上，最后才尝试模拟 Ctrl+C
pot_translate --speak "text"         # 朗读文本
pot_translate --screenshot out.png   # 绘制设置页并保存为 PNG
pot_translate --backup               # 备份配置与历史
pot_translate --restore FILE         # 从备份 zip 恢复
pot_translate --list-languages
pot_translate --list-plugins
pot_translate --install-plugin FILE.potext
pot_translate --remove-plugin NAME
pot_translate --plugin-translate NAME "text"
pot_translate --plugin-recognize NAME screenshot.png
pot_translate --plugin-tts NAME "text" out.mp3
```

已有一个实例在运行时，再次启动只会让该实例显示设置窗口，然后立即退出。

## 本地调用接口

服务默认监听 `127.0.0.1:60828`：

- `POST /translate`，请求体为待翻译文本
- `GET /config`、`/show`、`/selection_translate`、`/input_translate`
- `GET /ocr_recognize`、`/ocr_translate`
- `GET /ocr_recognize?screenshot=false`、`/ocr_translate?screenshot=false` 复用外部截图
  （`$XDG_CACHE_HOME/com.pot-app.desktop/pot_screenshot_cut.png`）

示例：

```sh
curl "127.0.0.1:60828/selection_translate"
curl "127.0.0.1:60828/ocr_translate?screenshot=false"
```

设置 → 通用设置 → 本地调用服务器会显示并可复制当前端口对应的命令。

## 插件

插件是包含 `info.json`、`main.js` 与图标的 zip 包，安装后解压到 `com.pot-app.desktop/plugins/<类型>/<名称>/`，与原版目录一致，已安装的插件可直接复用。

`info.json` 的 `needs` 字段决定插件在设置页显示的配置项，例如百度翻译的 App ID / Secret Key、DeepSeek 翻译的 API 密钥 / 思考模式 / 推理强度。

`main.js` 在 QuickJS 沙箱中运行，可用的工具与原版一致（`tauriFetch`、`http`、`readBinaryFile`、`readTextFile`、`Database`、`CryptoJS`、`run`、`cacheDir`、`pluginDir`、`osType`）。

`POT_PLUGIN_DIR` 可以把插件目录指向其他位置，便于调试。

## 文件位置

配置与历史保存在平台配置目录下的 `pot-rs` 中（Linux 为 `~/.config/pot-rs/`）：

- `config.json`：设置
- `history.json`：历史记录
- `pot-rust.log`：日志
- `backups/`：备份 zip

设置 → 备份提供打包与恢复，等价于 `--backup` / `--restore`。

## 构建说明

- 依赖 Rust 2024 edition 工具链。
- Linux 需要 `wayland-client` 相关开发库；OCR 需要 `tesseract` 及对应语言包；截图需要 `grim` + `slurp`。
- 软件渲染使用 `libGL`（Mesa），无需专有驱动。

## 打包与版本

本地生成 AppImage：

```sh
scripts/build-appimage.sh        # 产物在 dist/
scripts/install-appimage.sh      # 构建并覆盖安装到 ~/AppImages/pot-rust.appimage
```

`~/AppImages/pot-rust.appimage` 由 Gear Lever 管理（首次注册：`gearlever --integrate ~/AppImages/pot-rust.appimage -y`）；开机自启和 Alt+R / Alt+E 调用脚本都指向这个固定路径，重新构建覆盖后无需改动其它配置。

产物在 `dist/`：`pot-rust_<版本>_x86_64.AppImage` 与同名 `.sha256`。脚本会下载 `appimagetool`、strip 二进制、打包桌面项与图标，并附带 GPLv3 许可证。

版本规则：

- `X.Y.Z`：功能或修复足够的正式更新，推送 `vX.Y.Z` 标签后由 GitHub Actions 发布 Release。
- `X.Y.Z-N`：日常小优化，作为预发布记录；标签同样触发构建，Release 标记为 Pre-release。

推送到 `pot-rs` 分支时，Actions 只生成构建产物（Artifact），不会发布 Release；`Cargo.toml` 的版本必须与标签一致，否则构建失败。

AppImage 不打包系统库，运行需要：Mesa（`libGL`）、`libwayland`、`libxkbcommon`；OCR 另需 `tesseract` 及语言包。直接执行 AppImage 需要 `libfuse2`（Arch 包名 `fuse2`），没有 FUSE 时可用 `APPIMAGE_EXTRACT_AND_RUN=1 ./pot-rust_*.AppImage`。

## 许可证

pot-rust 是自由软件：你可以依据自由软件基金会发布的 GNU 通用公共许可证第 3 版（GPL-3.0-only）重新分发和/或修改本程序。

本程序是基于 pot-app/pot-desktop（同样以 GPL-3.0 发布）的修改版，按 GPLv3 第 5 条标注为修改版本，并保留原项目的版权声明。

本程序不提供任何担保，包括适销性或特定用途适用性的默示担保。完整条款见仓库根目录的 `LICENSE` 文件。
