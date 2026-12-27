<div align="center">
<img src="assets/icon.png" width="96" alt="Broom icon">

# Broom

Frees disk space. Tell it what to clean, check the plan, then approve it.

[Website](https://eiza-1.github.io/broom/) · [Download](https://github.com/Eiza-1/broom/releases/latest) · [What you can say](#what-you-can-say) · [What it cleans](#what-it-cleans) · [Safety](#safety) · [Build it yourself](#build-it-yourself)

<img src="assets/screenshot.png" width="720" alt="Broom's home screen: a box that asks what to clean, and the broom character beside piles of junk sized by the space they use">
</div>

## Install

Get the file for your computer from the [latest release](https://github.com/Eiza-1/broom/releases/latest).

| System | File | Then |
| --- | --- | --- |
| Windows 10 and 11, 64-bit | `setup.exe` | Run it. It doesn't need administrator rights |
| Linux, 64-bit Intel or AMD | `linux-x64.tar.gz` | Unpack it and run `./install.sh` |
| macOS, Apple silicon and Intel | `macos.zip` | Unzip it and move Broom to Applications |

Broom isn't code-signed yet, so Windows and macOS will warn you or block it. On a Mac, allow it in System Settings > Privacy & Security. On Windows, Smart App Control may block it completely. Don't turn that off just for Broom: some versions of Windows can't turn it back on without a reset.

There's no phone version. Android and iOS don't let one app clean another app's files.

## What you can say

| Type this | Broom plans to |
| --- | --- |
| `clear temp` | Clear temporary files, including `%temp%` on Windows |
| `clean my rust env` | Clear stale `target` folders and Cargo downloads |
| `full system clean` | Clear everything that's safe by default |
| `clean everything except chrome` | Do the same, but leave Chrome alone |
| `find duplicates` | List exact copies for you to choose from |
| `call me Boss` | Change what it calls you |

It runs on your computer with fixed rules. If it doesn't understand, it does nothing.

## What it cleans

| Group | Includes |
| --- | --- |
| System | Temporary files, thumbnails, crash reports. On Windows, also update downloads and the safe parts of Disk Cleanup |
| Browsers and apps | Chrome, Edge, Brave, Firefox, VS Code, Cursor, Discord, Slack and others. Cache only |
| Developer caches | Cargo, npm, pnpm, Yarn, pip, uv, Go, Gradle, Android, Xcode, Electron, NuGet, Docker leftovers, `__pycache__` |
| Your projects | `target`, `node_modules`, `.venv`, `dist`, `.next`, Flutter and Gradle builds |
| Check before deleting | Recycle Bin, the old Windows version left by an upgrade, AI models, Playwright and Puppeteer browsers, NuGet packages, Nuvio videos |

Other tools:

- **Files:** duplicates, blurry photos, old screenshots, and old photos and videos.
- **Big folders:** everything over 1 GB.
- **Quarantine:** holds files you aren't sure about, so you can put them back. 2 GB and 30 days by default.
- **Windows only:** unused apps, leftovers after an uninstall, debloat, freeing RAM and a weekly clean.

## Safety

- Nothing is deleted until you approve the plan, unless you turn on the weekly clean.
- Caches and builds are deleted for good. Photos and other files you pick go to the Recycle Bin or quarantine.
- Quarantined files are deleted for good when their time runs out.
- Projects you've worked on recently are never ticked. Neither are packages without a lock file.
- Installers and release programs are copied to `Documents/Broom saved installers` before a build is deleted. If that fails, the build stays.
- `~/.cargo/bin`, `~/.rustup` and your Downloads folder are never part of a clean.
- Open apps are skipped, and links to other folders are never followed.
- Broom sends nothing over the internet.

Every build runs a [real clean](tests/real-clean.sh) on Windows, Linux and macOS, then checks that personal files and recent projects survived.

## Build it yourself

You need [Rust](https://rustup.rs). Building the Windows installer also needs [NSIS](https://nsis.sourceforge.io) and Git Bash.

```sh
cargo test
cargo build --release
bash installer/build.sh   # or linux.sh, macos.sh
```

`broom --scan > report.txt` writes what would be cleaned to a file and deletes nothing.

## Help

[Report a problem](https://github.com/Eiza-1/broom/issues) · [License](LICENSE)

The fonts are [Gabarito](https://github.com/naipefoundry/gabarito) and [Figtree](https://github.com/erikdkennedy/figtree), under the SIL Open Font License.
