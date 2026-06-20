# 声笺二次开发指南

本文面向需要修改、调试或扩展声笺的开发者。项目采用 Tauri 2 + React 19 + TypeScript + Rust，当前优先支持 Windows。

## 1. 技术栈

| 层 | 技术 | 职责 |
|---|---|---|
| 桌面容器 | Tauri 2.11 | 窗口、IPC、文件对话框、发布 |
| 前端 | React 19、TypeScript、Vite 8 | 书架、阅读器、播放器和设置界面 |
| 后端 | Rust stable | 文件解析、SQLite、凭据、MiMo 请求和缓存 |
| 数据库 | SQLite（rusqlite bundled） | 书籍、章节、书签、进度、缓存索引、设置 |
| 播放 | Web Audio + AudioWorklet | PCM 队列、播放头标记和变速 |
| 网络 | reqwest + SSE | MiMo 流式语音响应 |

## 2. 开发环境

### Windows 必需组件

- Node.js 20 或更高版本。
- Rust stable，确保 `cargo` 在 PATH 中。
- Visual Studio 2022 C++ Build Tools，包含 MSVC x64 工具链和 Windows SDK。
- Microsoft Edge WebView2 Runtime。

安装依赖：

```powershell
npm install
```

启动 Tauri 开发模式：

```powershell
npm run tauri dev
```

仅调试前端：

```powershell
npm run dev
```

前端默认地址为 `http://localhost:1420`。

## 3. 项目结构

```text
mimo_tts/
├─ src/
│  ├─ App.tsx             # 主界面、阅读和朗读状态编排
│  ├─ styles.css          # 全局视觉与响应式布局
│  ├─ types.ts            # 前后端共享的 TypeScript 数据形状
│  └─ lib/
│     ├─ backend.ts       # Tauri 命令封装
│     └─ audio.ts         # AudioWorklet 播放器封装
├─ public/
│  └─ pcm-worklet.js      # PCM 队列、播放标记和变速处理
├─ src-tauri/
│  ├─ src/lib.rs          # Rust 后端、解析、数据库、TTS 和测试
│  ├─ src/main.rs         # 桌面入口；Release 隐藏控制台窗口
│  ├─ Cargo.toml
│  ├─ tauri.conf.json
│  └─ capabilities/
├─ docs/
├─ package.json
└─ vite.config.ts
```

## 4. 运行架构

1. React 通过 `src/lib/backend.ts` 调用 Tauri 命令。
2. Rust 从 SQLite 读取章节并按段落、句末标点生成 `TtsSegment`。
3. 前端启动朗读时，Rust 请求 MiMo 的流式接口。
4. Rust 解码 SSE 中的 Base64 PCM，并通过 Tauri `Channel` 推送前端。
5. `PcmPlayer` 把 PCM 写入 AudioWorklet 队列。
6. Worklet 播放到片段标记时通知 React，React 再更新高亮与进度。
7. 完整 PCM 封装为 24 kHz、16-bit、单声道 WAV，并写入本地缓存。

## 5. 核心数据类型

前端类型定义在 `src/types.ts`：

- `Book`：书籍元数据、格式、封面和进度。
- `Chapter`：章节正文、顺序和章节朗读指令。
- `Bookmark`：章节、段落偏移、标签和创建时间。
- `PlaybackState`：章节、段落、章节进度、模式、片段、速度。
- `Segment`：文本、段落范围、字符起止位置、缓存键和缓存状态。
- `AppSettings`：音色、风格、显示、缓存上限和隐私确认。

Rust 对外结构使用 `#[serde(rename_all = "camelCase")]`，新增字段时必须同步修改 TypeScript 类型。

## 6. Tauri 命令

前端封装位于 `src/lib/backend.ts`，Rust 注册位于 `src-tauri/src/lib.rs`。

| 分组 | 命令 |
|---|---|
| 书库 | `list_books`、`import_book`、`reparse_book`、`delete_book` |
| 章节 | `get_chapters`、`rename_chapter`、`set_chapter_instruction`、`merge_chapter_with_next`、`split_chapter` |
| 分段 | `segment_chapter` |
| 书签 | `add_bookmark`、`list_bookmarks`、`remove_bookmark` |
| 进度 | `save_playback_state`、`load_playback_state` |
| 设置 | `get_settings`、`save_settings` |
| 凭据 | `has_api_key`、`save_api_key`、`validate_api_key` |
| 缓存 | `cache_stats`、`clear_cache` |
| 语音 | `synthesize_segment` |

新增命令需要完成三步：

1. 在 Rust 中添加 `#[tauri::command]` 函数。
2. 加入 `tauri::generate_handler![...]`。
3. 在 `src/lib/backend.ts` 添加类型安全的 `invoke` 封装。

## 7. 本地数据库

数据库初始化位于 `init_db`。主要表如下：

- `books`
- `chapters`
- `bookmarks`
- `playback_state`
- `tts_cache`
- `settings`

当前迁移采用幂等 `ALTER TABLE`。新增字段时应：

1. 修改新库的 `CREATE TABLE`。
2. 为旧库添加可重复执行的迁移。
3. 增加迁移幂等性测试。

不要把 API Key 放进 SQLite。凭据服务名为 `mimo-novel-reader`，账户名为 `mimo-api-key`。

## 8. TXT 与 EPUB 解析

### TXT

`decode_text` 优先处理 BOM 和 UTF-8，再使用 `chardetng`，必要时回退 GB18030。`detect_txt_chapters` 使用中文章节正则拆分正文。

扩展章节规则时，应同时补充中文数字、卷、回、篇、番外等测试，避免普通正文被误判为标题。

### EPUB

解析流程为：

1. 读取 `META-INF/container.xml`。
2. 定位 OPF。
3. 读取 metadata、manifest 和 spine。
4. 按 spine 顺序提取 XHTML 正文。
5. 转换 ruby 注音和脚注。
6. 提取 `cover-image`。

ZIP 读取会拒绝绝对路径、父目录跳转和超过 20 MB 的单个资源。扩展解析器时不要绕过这些校验。

## 9. MiMo TTS 接入

当前固定配置：

```text
接口：https://api.xiaomimimo.com/v1/chat/completions
模型：mimo-v2.5-tts
格式：pcm16
采样率：24 kHz
声道：单声道
流式：true
```

请求中，朗读指令放在 `user` 消息，正文放在 `assistant` 消息。响应从以下 SSE 字段读取音频：

```text
/choices/0/delta/audio/data
```

实现细节请以[MiMo 官方文档](https://mimo.mi.com/docs/zh-CN/quick-start/usage-guide/audio/speech-synthesis-v2.5)为准。

### 分段与高亮

`SEGMENT_VERSION` 当前为 `v2-sentence-aligned`。正文按句号、问号、感叹号、分号和省略号拆分，单个超长句最多 500 个 Unicode 字符一片。

每个片段记录：

- `startParagraph` / `endParagraph`
- `startChar` / `endChar`

高亮必须使用字符区间，不要通过 `indexOf(text)` 反查位置，否则同一段出现重复句子时会定位错误。

修改分段算法后必须更新 `SEGMENT_VERSION`，让旧缓存自然失效。

## 10. 音频与缓存

缓存键由以下内容计算 SHA-256：

- 模型
- 分段算法版本
- 音色
- 朗读指令
- 正文片段

生成中写入 `.tmp`，成功后封装为 `.wav`；失败时删除临时文件。缓存索引记录大小和最后访问时间，并根据 `cacheLimitMb` 做 LRU 清理。

播放器标记必须在把对应片段 PCM 加入队列前调用 `markSegment`。高亮应响应 Worklet 发出的播放标记，不能在请求开始、请求完成或音频入队时提前切换。

## 11. 常见扩展方式

### 添加新音色

1. 在 `src/types.ts` 的 `Voice` 联合类型中添加名称。
2. 在 `src/App.tsx` 的 `VOICES` 中添加同名项。
3. 确认名称与 MiMo API 支持的 voice 完全一致。

### 添加朗读风格

在 `src/types.ts` 的 `PRESETS` 中增加键和值，并在设置面板加入对应选项。缓存键已包含最终指令，无需额外迁移。

### 添加阅读设置

1. 扩展 `AppSettings` 和 `DEFAULT_SETTINGS`。
2. 添加设置控件。
3. 在保存与加载时保持向后兼容。
4. 若影响布局，验证滚动、分页和窄窗口。

### 添加新的电子书格式

在 Rust 后端实现安全解析器，并扩展 `import_book` 的后缀分派和文件选择过滤器。解析结果统一转换为 `ParsedBook`，不要在前端直接读取本地文件。

## 12. 测试

前端类型检查与生产构建：

```powershell
npm run build
```

Rust 单元测试：

```powershell
cd src-tauri
cargo test
```

现有测试覆盖：

- 中文章节识别。
- GB18030 解码。
- EPUB spine 顺序。
- ruby 和脚注。
- 句子分段及字符位置。
- 缓存键和 WAV 头。
- SQLite 迁移幂等性。

涉及朗读链路的修改还应手工验证：开始、暂停、恢复、跳句、跨片段、高亮、倍速、缓存复用和断网播放。

## 13. 构建发布

构建便携 Release EXE：

```powershell
npm run tauri build -- --no-bundle
```

输出位置：

```text
src-tauri\target\release\mimo_novel_reader.exe
```

`src-tauri/src/main.rs` 在 Release 模式使用 Windows GUI 子系统，因此启动时不会显示控制台黑窗口。

当前 `tauri.conf.json` 中 `bundle.active` 为 `false`。若要生成 MSI 或 NSIS 安装包，需要启用 bundle、补充安装包配置，并执行：

```powershell
npm run tauri build
```

## 14. 安全与提交检查

- 不记录 API Key、请求头或完整凭据错误。
- 不把 Key 写入数据库、设置 JSON或前端状态持久化。
- EPUB 路径必须继续防止 Zip Slip。
- TTS 缓存键必须由后端重新验证，不能信任前端传入值。
- 不提交 `node_modules`、`dist`、`src-tauri/target`、本地数据库或音频缓存。
- 仓库中的原始音频素材与当前内置音色无关，修改功能时不要删除或覆盖。

## 15. 当前边界

## Android 开发与发布

需要 Java 17、Android SDK、NDK 27、platform-tools，以及四个 Rust 目标：

```powershell
rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
npm run tauri -- android init
npm run tauri -- android dev
npm run android:debug
```

Android 原生桥位于 `src-tauri/gen/android/app/src/main/java/com/local/mimo/`，负责文档选择、Keystore 和 Media3 后台播放。同步协议位于 `src-tauri/src/sync/`，协议版本为 1；Windows 使用签名 HTTP 主机和 UDP 45873 广播发现，Android 使用 HMAC 请求并把待同步状态持久化在 SQLite。

发布签名变量见 `.env.release.example`。真实 keystore 与密码不得提交：

```powershell
$env:ANDROID_KEYSTORE_PATH='C:\secure\mimo-release.jks'
$env:ANDROID_KEYSTORE_PASSWORD='...'
$env:ANDROID_KEY_ALIAS='mimo'
$env:ANDROID_KEY_PASSWORD='...'
npm run android:release
```

完整自动门禁：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/verify-release.ps1
```

- Windows 优先，其他平台未完整验收。
- 不支持 DRM EPUB。
- 不提供账号、云同步、音色克隆、音色设计或音频导出。
- 未缓存内容离线时无法生成朗读。
- 当前为单窗口本地应用，不提供远程服务端。

