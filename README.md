# PropertyModifier

轻量、便携的 Windows 原生文件属性编辑器。使用 Rust + Slint 构建，不依赖 WebView、Node、.NET、Java、FFmpeg、Office 或 Adobe 运行时。

![PropertyModifier](preview/native-final.png)

## 功能

- 查看并编辑常见文件的内嵌元数据与文件系统属性
- 从资源管理器拖放或通过系统文件对话框打开文件
- 默认跟随系统深浅色模式，也可在标题栏即时切换
- 使用 Windows Shell 提供的真实文件类型图标
- 修改字段后立即显示“未保存”状态
- 支持 `Ctrl+O` 打开文件、`Ctrl+S` 保存
- 保存前自动创建备份
- 临时文件写入 + 原子替换，避免中途写入损坏原文件
- 检测到加密或数字签名时拒绝覆盖原文件，避免破坏签名或数据
- 图片原本没有 EXIF 时，保存前会确认文件结构变化，并说明像素数据不会重新编码
- 只读字段保持可查看、可选中复制，并明确标注“只读”；不适用字段显示原因而非空白输入框

## 支持格式

| 类型 | 当前支持 |
|---|---|
| Office Open XML | `.docx` `.docm` `.dotx` `.dotm` `.xlsx` `.xlsm` `.xltx` `.xltm` `.xlsb` `.pptx` `.pptm` `.potx` `.potm` `.ppsx` `.ppsm` |
| 旧版 Office | `.doc` `.xls` `.ppt` 的标准摘要属性；自定义属性会保留但不编辑 |
| PDF | 未加密 PDF 的 Info、XMP、文档语言；加密或已签名 PDF 只读 |
| OpenDocument | `.odt` `.ott` `.ods` `.ots` `.odp` `.otp` 的核心元数据和用户自定义字段 |
| 图片 | JPEG、PNG、TIFF、WebP 的常用 EXIF 字段 |
| Matroska / WebM | `.mkv` `.mka` `.webm` 的 Segment Info、全局 Tags/SimpleTag；无全局标签时回退到首条音视频轨道，未识别标签会保留。未知尺寸、多 Segment、Segment CRC 等复杂结构只读 |
| 音频 / 视频 | MP3、FLAC、M4A、MP4、OGG、Opus、WAV、AIFF、AAC、APE、WV、MPC 的常见媒体标签（具体字段取决于格式） |
| 其他 | 文件大小、路径、时间戳、只读、隐藏、存档等文件系统属性 |

> 加密文件、受密码保护的文件和带数字签名的文件不会直接修改其内嵌元数据。

## 下载

最新 Windows 版本可从 [GitHub Releases](https://github.com/yitao-baka/PropertyModifier/releases) 下载，发布物为可双击运行的单文件 `PropertyModifier.exe`。

## 平台支持

当前版本仅支持 Windows 10/11 x64。Linux 版本已列入后续计划，但现阶段尚不支持，也没有确定的时间表；后续实现仍会优先保持原生、轻量和便携。

## 安全写回

- 保存时先在目标目录创建临时文件
- 自动生成 `.bak` 备份；已有同名备份时使用带时间戳的备份名
- 写入完成后原子替换目标文件
- 保留原文件的创建时间
- 内容损坏或写入失败时保留原文件
- Matroska 写入时仅重排标签：旧 Tags 原位替换为等长 Void，新 Tags 追加到 Segment 末尾，并同步更新 Segment 尺寸、SeekHead 偏移及可安全重算的 CRC；音视频数据不重新编码

## 构建

要求 Windows 10/11 x64、Rust stable 和 MSVC 工具链。

```bash
cargo test
cargo build --release
```

项目通过 `.cargo/config.toml` 使用静态 CRT。最终产物是一个可双击运行的 exe：

```text
dist/PropertyModifier.exe
```

也可以从 `target/x86_64-pc-windows-msvc/release/PropertyModifier.exe` 获取新构建的版本。

## 目录

```text
src/             Rust 主程序与格式引擎
ui/              Slint 界面和图标资源
tests/fixtures/  格式读写测试样例
preview/         界面截图
```
