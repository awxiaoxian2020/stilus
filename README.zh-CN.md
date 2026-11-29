<div align="center">
  <img src="assets/icons/stilus.svg" width="96" height="96" alt="Stilus Logo" />
  <h1>Stilus</h1>
  <p><strong>一个用纯 Rust 编写的快速、原生、跨平台 Markdown 编辑器。</strong></p>

  <p>
    <a href="https://github.com/awxiaoxian2020/stilus/releases"><img src="https://img.shields.io/github/v/release/awxiaoxian2020/stilus?style=flat-square" alt="最新版本" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue?style=flat-square" alt="许可证: AGPL-3.0-only" /></a>
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey?style=flat-square" alt="支持平台: macOS | Windows | Linux" />
    <img src="https://img.shields.io/badge/built%20with-Rust-dca282?style=flat-square" alt="基于 Rust 构建" />
  </p>

  <p>
    <a href="README.md">English</a> | <strong>简体中文</strong>
  </p>
</div>

---

**Stilus** 是一款追求极致启动速度、沉浸式写作体验与高品质排版导出的原生桌面 Markdown 编辑器。全量采用纯 Rust 构建，不依赖 Electron、WebView、Node.js 或外部 LaTeX / Pandoc 环境——冷启动即开即用，内存占用极低，原生集成数学公式渲染、代码语法高亮、draw.io / Mermaid 图表以及面向学术与办公场景的 PDF / Word 导出能力。

## 核心特性

- **纯正原生，轻量疾速** — 基于纯 Rust GUI（`eframe` / `egui`）构建，告别浏览器内核带来的体积与内存负担。Windows 与 Linux 下为单个可执行文件，macOS 下为原生 Universal `.app` 应用包（同时支持 Apple Silicon 与 Intel）。
- **所见即所得与源码双视图**
  - **所见即所得块级编辑（默认）** — 在干净优雅的排版视图中沉浸阅读与写作。点击任意段落、标题、列表、表格、公式或代码块即可原位编辑，失焦即刻恢复渲染态；支持跨块拖拽选区与批量格式化。
  - **源码视图（`Ctrl+/` 或 `⌘/`）** — 一键切换至完整 Markdown 源码编辑器，支持 Markdown 与代码块语法高亮、行号栏显示以及当前行高亮。
- **内置 LaTeX 数学公式引擎（`$...$` 与 `$$...$$`）** — 内置纯 Rust 的 RaTeX 排版引擎并内嵌 KaTeX 字体，无需在系统中安装 TeX 环境即可直接渲染高分屏（HiDPI）行内公式与独立公式块。
- **原生 draw.io 图表渲染** — 支持在文档中直接解析并渲染 `drawio` / `mxgraph` XML 代码块，并在导出 PDF 时生成清晰的原生矢量图形。
- **原生 Mermaid 图表** — 纯 Rust 离线渲染 `mermaid` 代码块（流程图、时序图、类图、状态图、ER 图、甘特图、思维导图等），编辑器预览与 PDF 导出均可正常显示；无法解析时回退显示源码。
- **可视化交互式表格编辑** — 在网格视图中直接编辑 Markdown 表格：支持使用 `Tab` / `Shift+Tab` / `Enter` 在单元格间快速跳转，一键在下方/右侧插入或删除行列，以及快速切换列对齐方式（左对齐、居中、右对齐）。
- **中文加粗边界智能检测与修复** — 针对中文写作中常见的 `这是**（重点）**内容` 因紧邻中文标点导致 CommonMark 加粗失效的问题，编辑器会自动高亮提示，支持点击行内浮窗单行修复或通过 **编辑 → 修复强调标记** 一键修复全文。
- **出版级导出与 Word 深度协同**
  - **原生 PDF 导出** — 纯 Rust PDF 排版与字体子集化引擎，支持 PDF 书签大纲目录、可点击超链接、语法高亮代码块、高分辨率数学公式、表格、draw.io 矢量图及 Mermaid 图表。
  - **导出 Word（`.docx`）与“复制到 Word”** — 支持直接导出 `.docx` 文档或将选中内容/全文以 Word 专用富文本复制到剪贴板。内置标准中文学术/公文排版规范（Times New Roman + 宋体/黑体、1.5 倍行距、正文首行缩进 2 字符、标准三线表、公式内嵌高清图片，以及自动清理中英文与数字间的多余空格）。
  - **导出 ZIP（含本地图片）** — 一键将 Markdown 文档及其引用的所有本地图片打包为独立的 `.zip` 归档（图片自动整理至 `assets/image-*` 并重写文档内的相对路径），方便跨设备分享与归档。
- **工作区管理与文件安全**
  - 侧边栏集成 **文件树**（支持 `.md`、`.markdown`、`.mdown`、`.mkdn`、`.mdwn`、`.mkd`）与 **大纲目录** 快速跳转。
  - 支持文件新建、重命名、删除、复制路径及在系统文件管理器（Finder / 资源管理器）中定位。
  - **自动保存与外部修改冲突检测** — 已保存的文件在编辑后自动后台保存；当文件被外部程序修改时自动弹窗提示重新加载或保留当前修改。
  - **新文档只存在于内存** — 通过菜单或 `Ctrl/⌘+N` 新建的未命名文档在首次保存前不会写入磁盘；在侧边栏空白处右键可直接在工作区创建并保存新文件。
  - 内置 **查找与替换**（支持区分大小写），状态栏实时显示字数、字符数与行数统计。
- **个性化与多语言**
  - **主题外观**：支持跟随系统、浅色（Light）、深色（Dark）三种模式。
  - **界面语言**：支持跟随系统、简体中文、English。
  - **自定义快捷键**：在 **设置** 中可视化设置、修改或清除快捷键，自动检测按键冲突。
  - **更新检查与应用内更新**：启动后静默检查 GitHub Releases（默认每天最多一次，可在 **设置** 中关闭），也可从菜单手动检查。确认新版本后会下载完整安装包并校验 SHA-256；macOS 和 Windows 安装版可在重启时自动完成安装，Linux 与便携版会保留已校验的安装包供手动安装，并支持“稍后”和“跳过此版本”。自动检查在无法访问 GitHub 时保持静默。

---

## 安装指南

### 下载预编译安装包

前往 [**GitHub Releases**](https://github.com/awxiaoxian2020/stilus/releases) 下载对应系统的最新版本：

| 操作系统 | 架构 | 发布包 |
| :--- | :--- | :--- |
| **macOS** | Universal（`Apple Silicon` + `Intel` 通用） | `stilus-<version>-macos-universal.dmg`（拖拽安装）或 `.zip`（内含 `Stilus.app`） |
| **Windows** | `x86_64` | `stilus-<version>-windows-x86_64-setup.exe`（安装程序）或 `.zip`（便携版 `stilus.exe`） |
| **Linux** | `x86_64` | `stilus_<version>_amd64.deb`（Debian/Ubuntu）、`.AppImage` 或 `.tar.gz` |

> macOS 构建使用 ad-hoc 签名。首次打开时请右键点击应用并选择 **打开**，或在 **系统设置 → 隐私与安全性** 中允许运行。

### 从源码编译

#### 环境要求

- **Rust 工具链**：`1.92` 或更高版本（可通过 [rustup.rs](https://rustup.rs/) 安装）
- **Linux 系统依赖**（Ubuntu / Debian）：
  ```bash
  sudo apt-get update
  sudo apt-get install -y libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev libgtk-3-dev fonts-noto-cjk
  ```

#### 编译与运行

```bash
git clone https://github.com/awxiaoxian2020/stilus.git
cd stilus

# 以 Release 模式编译并启动
cargo run --release
```

编译完成后，可执行文件位于 `target/release/stilus`（Windows 下为 `target/release/stilus.exe`）。

#### 构建安装包

```bash
# macOS → dist/*.dmg 与 *.zip
bash scripts/package-macos.sh

# Linux → dist/*.deb 与 *.tar.gz
bash scripts/package-linux.sh
```

Windows 安装程序通过 NSIS 构建，脚本见 [`packaging/windows/stilus.nsi`](packaging/windows/stilus.nsi)，发布工作流中自动执行。

```bash
# 第三方许可声明（随发布包附带）
cargo install cargo-about --locked --features cli
bash scripts/generate-notices.sh
```

---

## 使用方法

你可以直接双击启动应用，也可以通过命令行传入文件夹或 Markdown 文件：

```bash
# 不传参数：打开默认工作区 ~/Documents/Stilus，并新建一个未命名文档
stilus

# 传入文件夹：将该文件夹作为工作区打开
stilus /path/to/notes

# 传入 Markdown 文件：打开其所在文件夹作为工作区并加载该文件
stilus /path/to/notes/document.md
```

从启动器启动时始终打开默认工作区并新建一个内存中的未命名文档，不会恢复上次会话；通过 **文件 → 打开文件…** 可选择 Markdown 文件并将其所在文件夹作为工作区。

### 支持的 Markdown 语法

Stilus 完整支持 CommonMark 与 GitHub Flavored Markdown (GFM) 及常用扩展语法：

- **行内格式**：`**加粗**`、`*斜体*`、`<u>下划线</u>`、`~~删除线~~`、`` `行内代码` ``、`^上标^`（或 `<sup>`）、`~下标~`（或 `<sub>`）、`[超链接](https://...)`、`![图片](path/to/img.png)`、`[^脚注]`
- **标题与块结构**：`# 一级标题` 至 `###### 六级标题`、引用块（`>`）、分隔线（`---`）
- **GitHub 提示块（Alerts）**：`> [!NOTE]`、`> [!TIP]`、`> [!IMPORTANT]`、`> [!WARNING]`、`> [!CAUTION]`
- **列表**：无序列表（`-`、`*`）、有序列表（`1.`）、可交互勾选的任务列表（`- [ ]`、`- [x]`，支持拖拽调整缩进层级）
- **代码块**：围栏代码块（` ```lang `），内置数百种编程语言语法高亮，并带圆角卡片、语言标签与一键复制
- **数学公式**：行内公式 `$E = mc^2$`，以及独立公式块 `$$ ... $$` 或 `\[ ... \]`
- **图表**：包含 draw.io XML 的 ` ```drawio ` 或 ` ```mxgraph ` 围栏代码块，以及原生渲染的 ` ```mermaid ` 代码块
- **表格**：GFM 管道表格，支持可视化网格编辑与列对齐控制

---

## 默认快捷键

以下所有快捷键均可在 **设置 → 快捷键** 中按需自定义或清除：

| 功能 | Windows / Linux | macOS |
| :--- | :--- | :--- |
| **保存** | `Ctrl + S` | `⌘ + S` |
| **另存为** | `Ctrl + Shift + S` | `⇧ + ⌘ + S` |
| **打开文件夹** | `Ctrl + O` | `⌘ + O` |
| **新建文件** | `Ctrl + N` | `⌘ + N` |
| **查找** | `Ctrl + F` | `⌘ + F` |
| **查找与替换** | `Ctrl + H` | `⌥ + ⌘ + F` |
| **导出 PDF** | `Ctrl + Shift + E` | `⇧ + ⌘ + E` |
| **显示 / 隐藏侧边栏** | `Ctrl + Shift + L` | `⇧ + ⌘ + L` |
| **切换源码视图** | `Ctrl + /` | `⌘ + /` |
| **打开设置** | *顶部菜单 → 设置* | `⌘ + ,` |
| **退出** | `Ctrl + Q` | `⌘ + Q` |

---

## 参与贡献

欢迎提交 Issue 反馈问题、提出功能建议或直接发起 Pull Request！参与本项目即表示同意遵守[行为准则](CODE_OF_CONDUCT.md)。

1. Fork 本仓库并创建你的特性分支（`git checkout -b feat/amazing-feature`）。
2. 运行代码格式检查与测试套件，确保所有用例通过：
   ```bash
   cargo fmt --check
   cargo test --locked
   ```
3. 提交更改并发起 Pull Request。

---

## 代码签名策略（Code signing policy）

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- 提交者与审阅者：[Xavi Lee](https://github.com/awxiaoxian2020)（仓库所有者）
- 签名审批者：[Xavi Lee](https://github.com/awxiaoxian2020)

隐私政策：This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

---

## 致谢

感谢 [Linux.do](https://linux.do) 社区的交流、反馈与支持。

---

## 开源许可

Stilus 采用 [**GNU Affero General Public License v3.0 only (AGPL-3.0-only)**](LICENSE) 许可证开源。

项目中内置资源及第三方依赖库（包括 KaTeX 字体、RaTeX、syntect、two-face 等）的许可声明详见 [`assets/licenses/`](assets/licenses/) 目录；发布包内另附自动生成的 `THIRD_PARTY_NOTICES.txt`，覆盖全部 Rust 依赖。
