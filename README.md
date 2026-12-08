# OFD Manager

一个跨平台的 **OFD** 文档阅读、验签与转换工具。OFD 即开放版式文档
（GB/T 33190-2016），是中国广泛用于电子发票、民航行程单、电子证照和政务
公文的国家固定版式文档标准。

[English](README_en.md) · [**在线 WebAssembly 离线体验（零上传）**](https://feuvan.github.io/ofdmanager/)

项目以可移植的纯 Rust 核心实现高保真 OFD **解析、渲染、验签与 PDF 转换**，
并在此基础上构建命令行工具、跨平台 Tauri v2 桌面应用（macOS / Windows /
Linux）、**纯浏览器 WebAssembly 静态离线应用**以及 macOS Quick Look 原生预览扩展。

> 当前状态：**v0.5.1，可用于日常生产环境**。引擎已覆盖主流电子发票、民航
> 行程单、电子证照与多版本政务公文，并通过 30 组黄金图像回归测试与真实
> 国密/RSA 签名样本验证。

## 项目组成

- **`crates/ofd-core`**：纯 Rust 核心库（字节输入 → 模型 / 文本 / RGBA 位图
  / 验签报告输出），无文件系统、网络或 UI 依赖，内置只读国家根证书数据，
  保持 `wasm32` 可移植边界。
- **`crates/ofd-pdf`**：流式可检索 PDF 导出引擎（含不可见 CJK 文本层）与
  矢量 PDF / JSON 验签审计报告生成器。
- **`crates/ofd-trust`**：防篡改持久化信任库与官方 HTTPS 同步引擎（支持国家
  电子认证根证书、运营 CA、注销列表 CRL 自动与手工同步）。
- **`crates/ofd-cli`**：全功能命令行工具，支持 `info`、`text`、`render`、
  `convert`、`verify` 与 `trust sync/list`。
- **`crates/ofd-wasm`**：面向 `wasm32-unknown-unknown` 的 `wasm-bindgen` 绑定，
  将 `ofd-core` + `ofd-pdf` 完整编译至浏览器端运行。
- **`crates/ofd-quicklook`**：为 macOS Quick Look 扩展提供 C ABI 的渲染静态库。
- **`apps/desktop`**：基于 Tauri v2、React 与 TypeScript 的跨平台桌面应用。
- **`apps/web`**：基于 Vite + React + WebAssembly 的零上传纯前端静态阅读与验签应用
  （自动发布至 [GitHub Pages](https://feuvan.github.io/ofdmanager/) 及 GitHub Release 离线静态包）。

## macOS 首页截图

![OFD Manager macOS app 首页](docs/macos-home.png)

## 已实现功能

- **GB/T 33190-2016 完整渲染与版式支持**：
  - 文本（含竖排、按字形显式 `DeltaX`/`DeltaY` 定位、`CGTransform` 映射）、
    矢量路径（含弧线与贝塞尔）、渐变（线性/径向）、底纹（`Pattern`）、
    复合对象（`CompositeObject`）、路径与文字裁剪（`Clip`）、图层与对象级
    透明度、`ImageMask`/边框、`moxcms` ICC 色彩管理、TIFF / JBIG2 / JPEG /
    PNG / BMP 图像及 GB18030 XML 解码。
  - 支持多文档（`DocBody`）与历史版本（`Versions`）切换、扩展与自定义标引
    （`Extensions` / `CustomTags`）、附件查看与保存、页面交互动作（`Goto` /
    `URI` / `GotoA`）、打印模式（遵循 `Print="false"`）与阅读器首选项/权限展示。
- **高保真跨平台字体引擎**：
  - 基于 Google Fonts 维护的 `skrifa` + `fontdb`，严格优先使用文档内嵌字体
    （TTF / OTF / CFF / bare-CFF）。
  - 未内嵌字体时优先匹配本机声明字体，并使用可合法再分发的 **SIL OFL 1.1
    Noto Serif SC / Noto Sans SC** 作为确定性后备；支持按字符回退、`.ttc`
    字体集合按文件去重，以及跨平台替代字体的 `DeltaX` 槽宽水平适配（消除
    Windows 宋体半宽 ASCII 在非 Windows 替代字体下的字形重叠）。
- **四层电子签章验签与内置国家信任库**：
  - **电子签章渲染**（GB/T 38540 / GM/T 0031）：支持位图印章、嵌套矢量 OFD
    印章与跨页骑缝章裁剪。
  - **四层密码学验签**：受保护文件摘要校验（SM3 / SHA-256 / SHA-1 / MD5）+
    未覆盖文件审计、`Signature.xml` 绑定校验（含 GB/T 33190 §18.2.1 预杂凑
    CMS `SM3(SM3(Signature.xml))`）、国密 `SM2-with-SM3` 与纯 Rust
    `RSASSA-PKCS1-v1_5` 验签、SESeal 制章人验签与防视觉伪造检测。
  - **内置防篡改国家根证书 + 官方同步 + CRL 吊销拦截**：将 7 张国家电子认证
    根证书（NRCAC SM2/RSA）、国税电子发票 CA（`taxca.p7b`）及 6 张级联国家
    根的西部 CA / 航信 SM2 子 CA 编译进只读 `.rodata`，抵御本地文件系统 Hook
    替换；支持每 24 小时自动同步与分项手工同步（根证书 / 应用证书 / 注销列表
    CRL），所有同步入库与落盘重载均做多跳根链密码学验签与 SHA-256 校验。
- **PDF 导出、文本检索与桌面端体验**：
  - 支持流式**可检索 PDF**（可复制/搜索中文）、图像型 PDF 与高 DPI PNG 导出、
    多文档批量转换队列（支持页码范围、冲突策略与取消）、PDF/JSON 验签报告导出。
  - 桌面端内置透明文本选择层、跨页全文检索高亮、缩略图、目录大纲、原生打印、
    信任库管理弹窗、文件拖放与深色模式。
- **macOS Quick Look 原生预览**：在 Finder 中选中 `.ofd` 按空格即可预览多页
  内容并显示缩略图（macOS 12+）。
- **供应链安全**：CI 强制执行 `cargo-deny`（零已知 CVE、零未维护依赖）与
  确定性 CycloneDX 1.5 SBOM（`sbom.cdx.json`）校验，每次发布均附带
  `SHA256SUMS.txt` 与 SBOM 清单。

当前已知少量边角缺口：CCITT/G4 压缩图像、`GouraudShd`/`LaGouraudShd` 网格
渐变以及极少数非标准混合模式。

## 快速开始

要求：较新的 Rust 工具链（构建桌面端另需 Node.js 20+）。

```bash
# 查看文档元数据、字体解析、版本、附件与告警
cargo run -p ofd-cli -- info invoice.ofd [--json]

# 提取阅读顺序文本（可选逐行坐标 JSON）
cargo run -p ofd-cli -- text invoice.ofd [--page 0] [--json]

# 将指定页面渲染为 300 DPI PNG（支持裁剪区域与打印模式）
cargo run -p ofd-cli -- render invoice.ofd out.png --dpi 300 [--page 0] [--region 0,0,800,400] [--for-print]

# 转换为可检索 PDF（支持页码范围与图像型 PDF）
cargo run -p ofd-cli -- convert invoice.ofd out.pdf --dpi 300 [--pages 1-3] [--image-only]

# 同步官方国家根证书、应用 CA 与注销列表 CRL（可按类别单独同步）
cargo run -p ofd-cli -- trust sync [--roots] [--app-cas] [--crls]
cargo run -p ofd-cli -- trust list

# 校验签名完整性、SM2/RSA 真实性、证书链与 CRL 吊销状态（可导出 PDF 验签报告）
cargo run -p ofd-cli -- verify invoice.ofd [--ca custom.p7b] [--crl extra.crl] [--report audit.pdf] [--json]
```

获取可自由再分发的确定性 **SIL OFL 1.1** 中文字体（Noto Serif SC / Noto Sans SC，
约 40 MB，不提交至 Git）：

```bash
scripts/fetch-fonts.sh
```

## macOS Quick Look 预览

桌面应用内置两个 macOS Quick Look 扩展（`.appex`），随 `.app` 一起分发：

- **预览**（`OFDQuickLookPreview`）：在 Finder 中选中 `.ofd` 文件按空格，
  直接查看原生渲染的多页预览（默认最多前 32 页、144 DPI）。
- **缩略图**（`OFDQuickLookThumbnail`）：在 Finder 图标视图和快速查看列表中
  显示首页缩略图。

| 项目 | 说明 |
| --- | --- |
| 系统要求 | 扩展需要 macOS 12+；应用本体的平台要求不变 |
| 支持的 UTI | `public.ofd`（macOS 27.2+ 系统声明）和 `com.ofdmanager.ofd`（应用导出，旧系统回退） |
| 安装 | 把 `OFD Manager.app` 放到 `/Applications`（或其他被 LaunchServices 索引的位置）并至少启动一次，扩展才会注册 |
| 验证 | Finder 中选中 `.ofd` 按空格；或 `qlmanage -p invoice.ofd`、`qlmanage -x -t -s 512 -o out invoice.ofd` |

macOS 27.2 起系统自带 OFD Quick Look 扩展（`com.apple.OFDPreview`）。若系统扩展
和应用扩展同时启用，可以在「系统设置 > 通用 > 登录项与扩展」中调整，也可以用
`pluginkit` 选择：

```bash
# 优先使用本应用的预览扩展；恢复系统扩展：pluginkit -e default -i com.apple.OFDPreview
pluginkit -e use -i com.ofdmanager.desktop.quicklook.preview
pluginkit -e ignore -i com.apple.OFDPreview
```

构建方式、验证步骤与架构说明见 [`docs/quicklook.md`](docs/quicklook.md)。

## 项目结构

```text
crates/
  ofd-core/       纯 Rust 核心（解析 → 模型 → 文本 → 位图 → 验签），内置只读国家根证书。
  ofd-pdf/        流式可检索 PDF 导出与 PDF/JSON 验签审计报告。
  ofd-trust/      防篡改本地信任库与官方 HTTPS 证书/CRL 同步引擎。
  ofd-cli/        命令行工具（info / text / render / convert / verify / trust）。
  ofd-quicklook/  macOS Quick Look 扩展使用的 C ABI 渲染静态库。
apps/desktop/     基于 Tauri v2、React 和 TypeScript 的跨平台桌面应用。
  macos/quicklook/  macOS Quick Look 预览 / 缩略图扩展（Swift + .appex）。
fixtures/         OFD 测试样本与 96 DPI 黄金图像回归基准。
docs/             GB/T 33190 标准及相关架构文档。
scripts/          fetch-fonts.sh、build-quicklook.sh、generate-sbom.py、install-hooks.sh。
```

## 构建与测试

```bash
cargo build --workspace
cargo test --workspace --locked
```

测试套件包含 **30 组黄金图像回归测试**，自动检测布局、颜色与字体渲染回归。

桌面端前端与 SBOM 检查：

```bash
npm --prefix apps/desktop ci
npm --prefix apps/desktop run lint
npm --prefix apps/desktop run test
npm --prefix apps/desktop run build
python3 scripts/generate-sbom.py --check
```

macOS Quick Look 扩展自检与完整桌面端打包：

```bash
scripts/build-quicklook.sh --check
cd apps/desktop && npx tauri build --bundles app
```

## Git 提交检查

启用项目共享的 pre-commit hook（每个 clone 执行一次）：

```bash
scripts/install-hooks.sh
```

Hook 会检查暂存区空白，并按改动范围自动执行与 CI 一致的 Rust 格式化、Clippy、
全量测试、前端 lint/test/build 以及 CycloneDX SBOM 新鲜度检查。

## 路线图

- 持续完善 GB/T 33190 核心渲染与四层国密/RSA 验签引擎（开放内核，可审计）
- 社区桌面端易用性打磨（最近文件、多标签页、完整多级证书链树、中英双语）
- 商业化发行版（私有仓）：基于本开源内核构建 iOS / Mac App Store 发行版及报销/发票 Pro 工作流（多发票 A4 拼版、批量查重与财务汇总等）

## 参考标准

- **GB/T 33190-2016**：电子文件存储与交换格式 版式文档（OFD）
- **GB/T 38540-2020 / GM/T 0031**：安全电子签章密码技术规范（SES）
- **GM/T 0010 / RFC 5652**：SM2 密码算法加密签名消息语法规范（CMS）
- **GB/T 32905 / GB/T 32918**：SM3 密码杂凑算法 / SM2 椭圆曲线公钥密码算法
- **RFC 5280 / RFC 8017**：X.509 证书链与 CRL 吊销列表 / RSA PKCS#1 v1.5 验签

## 开源内核（Open Core）与许可证

本仓库采用 **MIT OR Apache-2.0** 双重开源许可（可任选其一遵守），完整条款见
[`LICENSE-MIT`](LICENSE-MIT) 与 [`LICENSE-APACHE`](LICENSE-APACHE)，
第三方依赖、字体与证书归属见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)。

- **本公开仓库（MIT OR Apache-2.0）**：核心引擎 `ofd-core`、`ofd-pdf`、`ofd-trust`、
  `ofd-wasm`、`ofd-quicklook`、命令行工具 `ofd-cli`、社区版桌面端 `apps/desktop` 及
  零上传 WebAssembly 网页版 `apps/web`。核心渲染与国密/RSA 验签逻辑坚持公开可审计。
- **商业发行版（独立私有仓库）**：面向 iOS / Mac App Store 上架的原生封装、沙盒与
  StoreKit 集成，以及面向企业/报销场景的 Pro 增值工作流，基于本公开仓库的开源内核构建。
- **贡献说明**：除非另有书面声明，向本仓库提交的贡献（Contribution）将依据 Apache-2.0
  第 5 条按同样条款以 **MIT OR Apache-2.0** 双重许可授权。
- **品牌与商标**：上述开源许可仅授予源代码使用权限，不授予使用「OFD Manager」产品名称、
  应用图标或官方品牌标识用于第三方商店重新上架或易混淆分发的权利。

## 字体与测试文件说明

内嵌字体的文档将直接使用其内嵌字形渲染。对于未内嵌字体的文档，渲染器优先使用
本机已安装的声明字体，并以 **SIL OFL 1.1** 授权的开源 **Noto Serif SC /
Noto Sans SC**（通过 `scripts/fetch-fonts.sh` 获取，零闭源微软字体）作为跨平台
确定性后备字体，满足商业与 App Store 合规再分发要求。

`fixtures/` 中的 OFD 测试文件及其来源链接、SHA-256 校验值和许可说明见
[`fixtures/README.md`](fixtures/README.md)。
