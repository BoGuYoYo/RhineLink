# RhineLink

基于 **Tauri 2（Rust + React/TypeScript）** 的远程办公 + 游戏串流统一编排桌面软件：

- **组网穿透**：Tailscale（WireGuard 内网 `100.64.0.0/10`，零公网暴露）
- **音视频串流**：Sunshine（被控端） + Moonlight Qt（控制端），不修改也不静态链接其源码（GPLv3 进程边界合规）
- **核心能力**：
  - **设备与链路发现**：Tailscale 节点状态轮询、直连 / DERP 中继识别与延迟测速
  - **办公 + 游戏双场景预设**：办公（原生分辨率 + YUV 4:4:4 清晰文字 + 绝对鼠标）/ 游戏（低延迟高帧率 + 手柄直通）/ 弱网及自定义预设 + 基于链路质量的自动推荐
  - **安全 Host Agent (`:47100`)**：仅绑定 Tailscale IP、拒绝非 `100.64.0.0/10` 来源；基于 **Ed25519** 对完整 `path + query`、关键上传头与请求体签名（±60s 时间窗 + 有界 Nonce 防重放）；6 位 SAS 安全核对码互信（`request_id` 绑定、5 分钟过期、按 IP 限流）；未互信 `/v1/hello` 最小化暴露设备指纹
  - **本地凭据与提权安全**：Sunshine API 使用 `rustls` 真 SHA-256 证书指纹固定且仅限回环；私钥优先存 Windows 凭据管理器，fallback 使用 Windows DPAPI 加密 + 仅当前用户 ACL；UAC 提权通过 Win32 `ShellExecuteExW` + 一次性内存命名管道传参，敏感密码不落盘；`winget` 依赖安装严格白名单直调
  - **办公增强**：串流期剪贴板双向同步（文本 + PNG 图片，含 IHDR 防解压炸弹校验、WS 大小/速率限制与连续错帧断连）、4MB 分片校验文件传输（Manifest 一致性校验、16GB/4096 分片上限、1 小时 TTL 自动清理、原子 `.partial` 落地 + Taildrop 兜底）、远程电源与 WOL 中继唤醒
  - **显示器 Hook 与可靠性**：Sunshine `prep-cmd` 场景 hook（崩溃自动还原分辨率/刷新率）、配置文件原子写入（`sync_all` + `.bak` 损坏恢复）、一键 9 项链路/显卡/端口诊断与脱敏诊断包导出

> **安全边界说明**：Ed25519 请求签名提供应用层身份认证与请求完整性校验，传输层加密与机密性由 Tailscale WireGuard 隧道提供。

## 快速开始

### 1. 环境准备（免单独去官网下载）
- 首次打开 RhineLink，在引导向导中点击 **「一键配置全部缺失环境」** 即可自动完成：
  - **Moonlight 便携版**与 **Sunshine 便携版**：自动从官方 GitHub Releases 拉取、强制校验官方 SHA-256 指纹、防 Zip-Slip 安全解压到 `%LOCALAPPDATA%\RhineLink\runtime\`（无需管理员权限，后续升级自动保留 Sunshine `config/`）。
  - **Tailscale 官方稳定版**：自动从 `pkgs.tailscale.com` 拉取 amd64 MSI + `.sha256` 校验并拉起静默安装（仅需确认一次 UAC）。
  - 如果本机已预先安装过系统版三件套，RhineLink 会自动复用，也可在「系统设置 → 内置运行环境托管下载器」中随时切换或检查更新（支持可选 HTTPS GitHub 下载加速镜像）。
- 若被控端装有 Parsec / MuMu / GameViewer 等虚拟显卡，请在「被控端 Host」页点击 **一键初始化 Sunshine**，自动锁定物理独立显卡并收紧防火墙。

### 2. 开发与测试
```powershell
npm install

# 前端类型检查、构建与 Vitest 单元测试
npm run build
npm test

# Rust 后端单元测试与安全/并发集成测试
cd src-tauri
cargo test

# 开发模式运行
cd ..
npm run tauri dev

# 构建 All-in-One 离线整合 NSIS 安装包（内置 Moonlight 便携版 + Sunshine 便携版 + Tailscale MSI）
powershell -ExecutionPolicy Bypass -File scripts/prepare-offline-bundle.ps1
npm run tauri build
```

## 第三方组件许可
参见 [THIRD_PARTY_LICENSES.md](./THIRD_PARTY_LICENSES.md)。
