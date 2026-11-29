<div align="center">
  <img src="assets/icons/stilus.svg" width="96" height="96" alt="Stilus Logo" />
  <h1>Stilus</h1>
  <p><strong>A fast, native, cross-platform Markdown editor built in pure Rust.</strong></p>

  <p>
    <a href="https://github.com/awxiaoxian2020/stilus/releases"><img src="https://img.shields.io/github/v/release/awxiaoxian2020/stilus?style=flat-square" alt="Latest Release" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--only-blue?style=flat-square" alt="License: AGPL-3.0-only" /></a>
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey?style=flat-square" alt="Platform: macOS | Windows | Linux" />
    <img src="https://img.shields.io/badge/built%20with-Rust-dca282?style=flat-square" alt="Built with Rust" />
  </p>

  <p>
    <strong>English</strong> | <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

---

**Stilus** is a lightweight desktop Markdown editor designed for speed, clarity, and publishing-ready output. Built entirely in Rust without Electron, WebView, or external runtime dependencies, it launches instantaneously, uses minimal memory, and renders everything natively—from LaTeX math and syntax-highlighted code blocks to draw.io and Mermaid diagrams, and print-ready PDFs.

## Highlights

- **Native & Blazing Fast** — Pure Rust GUI (`eframe` / `egui`) with zero browser or Node.js overhead. Single self-contained binary on Windows and Linux, and a native Universal `.app` bundle on macOS.
- **Dual Editing Experience**
  - **WYSIWYG Block Mode** — Read and write in a clean, distraction-free typeset view. Click any paragraph, heading, list, table, formula, or code block to edit it in place, or drag across multiple blocks for cross-block selection.
  - **Source View (`Ctrl+/` or `⌘/`)** — Switch instantaneously to a full Markdown source editor featuring syntax highlighting, gutter line numbers, and active-line highlighting.
- **Built-in LaTeX Math (`$...$` & `$$...$$`)** — Native pure-Rust math typesetting powered by RaTeX with embedded KaTeX fonts. Renders inline and display formulas at crisp HiDPI resolution with no external TeX installation required.
- **Native draw.io Diagram Rendering** — Renders fenced `drawio` / `mxgraph` XML diagram blocks directly inside the document and exports them as sharp vector graphics in PDF.
- **Native Mermaid Diagrams** — Renders fenced `mermaid` blocks (flowcharts, sequence, class, state, ER, gantt, mindmap and more) fully offline with a pure-Rust renderer, in both the editor and exported PDFs; unsupported diagrams fall back to source.
- **Interactive Visual Table Editor** — Edit Markdown tables directly in a visual grid. Navigate cells with `Tab` / `Shift+Tab` / `Enter`, insert or delete rows and columns, and switch column alignments (`Left`, `Center`, `Right`) with one click.
- **Smart CJK Emphasis Repair** — Automatically detects CommonMark bold spans (`**...**`) that fail to render when adjacent to CJK punctuation (e.g., `这是**（重点）**内容`). Fix individual lines via an inline popup or repair the entire document at once via **Edit → Fix Emphasis**.
- **Publishing-Grade Export & Word Interoperability**
  - **PDF Export** — Pure-Rust PDF engine with automatic system font subsetting, PDF bookmark outlines, clickable links, syntax-highlighted code blocks, high-DPI math formulas, tables, draw.io vector diagrams, and Mermaid diagrams.
  - **Word (`.docx`) Export & Copy for Word** — Exports `.docx` documents or copies rich formatted content to the clipboard ready to paste into Microsoft Word, styled with clean academic typography (Times New Roman + SimSun/SimHei, 1.5× line spacing, first-line paragraph indent, three-line tables, embedded formula images, and automatic CJK/Latin spacing cleanup).
  - **ZIP Bundle with Local Images** — Packages your Markdown file together with all referenced local images into a portable `.zip` archive (`assets/image-*`) with automatically rewritten relative paths.
- **Workspace & File Safety**
  - Sidebar with **Files** tree (`.md`, `.markdown`, `.mdown`, `.mkdn`, `.mdwn`, `.mkd`) and live **Outline** navigation.
  - **Auto-Save** after edits for saved files, and real-time **External Change Detection** when a file is modified on disk by another tool.
  - **New documents start in memory** — `File → New` (or `Ctrl/⌘+N`) opens an untitled document that is written to disk only on the first save. Right-click the sidebar to create a note directly in the workspace.
  - Built-in **Find & Replace** with case-sensitivity toggle, plus live word, character, and line counts in the status bar.
- **Personalization & Bilingual UI**
  - **Themes**: Follow System, Light, and Dark modes.
  - **Languages**: Follow System, English, and Simplified Chinese (`中文`).
  - **Customizable Shortcuts**: Rebind or clear keyboard shortcuts in **Settings** with automatic conflict detection.
  - **Update Checks & In-App Updates**: Silently checks GitHub Releases at startup and at most once per day (configurable in **Settings**), with manual checks from the menu. After you confirm a new version, Stilus downloads the full package, verifies its SHA-256 checksum, and installs it on restart on macOS and installed Windows builds; Linux and portable builds keep the verified package for manual installation, with **Later** and **Skip This Version** options. Automatic checks stay silent when GitHub is unreachable.

---

## Installation

### Download Prebuilt Binaries

Download the latest release for your platform from [**GitHub Releases**](https://github.com/awxiaoxian2020/stilus/releases):

| Platform | Architecture | Package |
| :--- | :--- | :--- |
| **macOS** | Universal (`Apple Silicon` + `Intel`) | `stilus-<version>-macos-universal.dmg` (drag to Applications) or `.zip` (`Stilus.app`) |
| **Windows** | `x86_64` | `stilus-<version>-windows-x86_64-setup.exe` (installer) or `.zip` (portable `stilus.exe`) |
| **Linux** | `x86_64` | `stilus_<version>_amd64.deb` (Debian/Ubuntu), `.AppImage`, or `.tar.gz` |

> macOS builds are ad-hoc signed. On first launch, right-click the app and choose **Open**, or allow it under **System Settings → Privacy & Security**.

### Build from Source

#### Prerequisites

- **Rust toolchain**: `1.92` or newer ([rustup.rs](https://rustup.rs/))
- **Linux system libraries** (Ubuntu / Debian):
  ```bash
  sudo apt-get update
  sudo apt-get install -y libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev libgtk-3-dev fonts-noto-cjk
  ```

#### Compile & Run

```bash
git clone https://github.com/awxiaoxian2020/stilus.git
cd stilus

# Build and run in release mode
cargo run --release
```

The compiled binary will be located at `target/release/stilus` (or `target/release/stilus.exe` on Windows).

#### Build Installer Packages

```bash
# macOS → dist/*.dmg and *.zip
bash scripts/package-macos.sh

# Linux → dist/*.deb and *.tar.gz
bash scripts/package-linux.sh
```

Windows installers are produced with NSIS via [`packaging/windows/stilus.nsi`](packaging/windows/stilus.nsi), as done in the release workflow.

```bash
# Third-party notices (bundled into release packages)
cargo install cargo-about --locked --features cli
bash scripts/generate-notices.sh
```

---

## Usage

You can launch Stilus from your application launcher or directly from the command line:

```bash
# Open the default workspace (~/Documents/Stilus) with a new untitled document
stilus

# Open a specific folder as the workspace
stilus /path/to/notes

# Open a Markdown file and load its parent folder as the workspace
stilus /path/to/notes/document.md
```

Launching from the application launcher always opens the default workspace with a new untitled document; the previous session is not restored. Use **File → Open File…** to pick a Markdown file and make its folder the workspace.

### Supported Markdown Syntax

Stilus supports CommonMark and GitHub Flavored Markdown (GFM) along with rich extensions:

- **Inline formatting**: `**Bold**`, `*Italic*`, `<u>Underline</u>`, `~~Strikethrough~~`, `` `Inline code` ``, `^Superscript^` (or `<sup>`), `~Subscript~` (or `<sub>`), `[Links](https://...)`, `![Images](path/to/img.png)`, and `[^footnotes]`
- **Headings & Structure**: `# H1` through `###### H6`, blockquotes (`>`), and horizontal rules (`---`)
- **GitHub Alerts**: `> [!NOTE]`, `> [!TIP]`, `> [!IMPORTANT]`, `> [!WARNING]`, `> [!CAUTION]`
- **Lists**: Unordered (`-`, `*`), ordered (`1.`), and interactive task lists (`- [ ]`, `- [x]`) with drag-to-indent support
- **Code Blocks**: Fenced code blocks (` ```lang `) with syntax highlighting across hundreds of languages, shown in a rounded card with a language label and one-click copy
- **Mathematics**: Inline `$E = mc^2$` and display blocks `$$ ... $$` or `\[ ... \]`
- **Diagrams**: Fenced ` ```drawio ` or ` ```mxgraph ` blocks containing draw.io XML, and fenced ` ```mermaid ` blocks rendered natively
- **Tables**: GFM pipe tables with interactive visual cell editing and column alignment controls

---

## Default Keyboard Shortcuts

All application shortcuts below can be customized in **Settings**:

| Action | Windows / Linux | macOS |
| :--- | :--- | :--- |
| **Save** | `Ctrl + S` | `⌘ + S` |
| **Save As** | `Ctrl + Shift + S` | `⇧ + ⌘ + S` |
| **Open Folder** | `Ctrl + O` | `⌘ + O` |
| **New File** | `Ctrl + N` | `⌘ + N` |
| **Find** | `Ctrl + F` | `⌘ + F` |
| **Find and Replace** | `Ctrl + H` | `⌥ + ⌘ + F` |
| **Export PDF** | `Ctrl + Shift + E` | `⇧ + ⌘ + E` |
| **Show / Hide Sidebar** | `Ctrl + Shift + L` | `⇧ + ⌘ + L` |
| **Toggle Source View** | `Ctrl + /` | `⌘ + /` |
| **Settings** | *Menu → Settings* | `⌘ + ,` |
| **Quit** | `Ctrl + Q` | `⌘ + Q` |

---

## Contributing

Contributions, bug reports, and feature requests are welcome! By participating in this project, you agree to follow our [Code of Conduct](CODE_OF_CONDUCT.md).

1. Fork the repository and create your feature branch (`git checkout -b feat/amazing-feature`).
2. Run the test suite and ensure formatting passes:
   ```bash
   cargo fmt --check
   cargo test --locked
   ```
3. Commit your changes and open a Pull Request.

---

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Committers and reviewers: [Xavi Lee](https://github.com/awxiaoxian2020) (repository owner)
- Approvers: [Xavi Lee](https://github.com/awxiaoxian2020)

Privacy policy: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

---

## Acknowledgements

Thanks to the [Linux.do](https://linux.do) community for discussions, feedback, and support.

---

## License

Stilus is licensed under the [**GNU Affero General Public License v3.0 only (AGPL-3.0-only)**](LICENSE).

Third-party notices and licenses for bundled assets and libraries (including KaTeX fonts, RaTeX, syntect, and two-face) are available in [`assets/licenses/`](assets/licenses/). Release packages also include a generated `THIRD_PARTY_NOTICES.txt` covering all Rust dependencies.
