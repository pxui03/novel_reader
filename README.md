# 声笺 · MiMo 小说朗读

一款本地优先的 TXT / EPUB 桌面阅读器，使用 Xiaomi MiMo-V2.5-TTS 流式生成朗读音频。

## 文档

- [使用指南](docs/USER_GUIDE.md)
- [二次开发指南](docs/DEVELOPMENT_GUIDE.md)
- [Android 安装指南](docs/ANDROID_INSTALL.md)
- [局域网同步排障](docs/LAN_SYNC_TROUBLESHOOTING.md)

## 功能

- TXT 编码检测与中文章节识别、EPUB 目录/正文/封面解析
- 章节重命名、按段拆分、与下一章合并
- MiMo 内置中英文音色、朗读风格预设与自定义指令
- 24kHz PCM16 流式播放、顺序预生成、WAV 本地缓存与 LRU 清理
- 书签、断点续播、0.75×–2× 倍速、定时关闭、日间/夜间书页
- SQLite 本地书库；API Key 保存在 Windows 系统凭据库

## 运行

环境要求：Node.js 20+、Rust stable、Visual Studio C++ Build Tools、WebView2。

```powershell
npm install
npm run tauri dev
```

生产构建：

```powershell
npm run tauri build
```

若当前终端是在安装 Rust 之前打开的，请重新打开终端，确保 `cargo` 已加入 PATH。

## 首次使用

1. 打开“设置”，粘贴并验证 Xiaomi MiMo API Key。
2. 选择内置音色和朗读风格。
3. 从书架导入 `.txt` 或 `.epub` 文件。
4. 进入章节后点击底部播放键。首次朗读会确认文本片段将发送至 Xiaomi MiMo。

书籍副本、阅读进度、书签和音频缓存位于系统应用数据目录，不会上传到自建服务器。

## 测试

```powershell
npm run build
cd src-tauri
cargo test --lib
```

后端单元测试覆盖中文章节识别、TTS 切片、缓存键隔离和 WAV 封装。
