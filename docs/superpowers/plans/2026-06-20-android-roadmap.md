# 声笺 Android 开发总路线

设计依据：`docs/superpowers/specs/2026-06-20-android-app-design.md`

按以下顺序执行，每一阶段必须通过自己的完成门槛再进入下一阶段：

1. `2026-06-20-android-shared-foundation.md`：建立版本基线，拆分共享核心，加入稳定书籍/章节指纹与前端模块边界。
2. `2026-06-20-android-platform.md`：初始化 Tauri Android，完成文件导入、安全凭据、原生后台音频和手机/平板 UI。
3. `2026-06-20-lan-progress-sync.md`：完成 Windows 同步主机、Android 客户端、配对、鉴权、版本与冲突 UI。
4. `2026-06-20-android-release.md`：回归测试、真机/模拟器验收、签名构建和用户文档。

执行方式：当前线程使用 `superpowers:executing-plans` 连续执行；每个任务完成后运行规格中的测试门槛，并在阶段结束时做整体代码审查。
