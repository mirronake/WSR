[![Stars](https://img.shields.io/github/stars/mirronake/WSR?style=flat&label=stars&color=c25a00)](https://github.com/mirronake/WSR/stargazers)
![Built with AI](https://img.shields.io/badge/built%20with-AI-c25a00?style=flat)

# WSR

Windows Search Replace: fast search for the Windows 11 Start menu, powered by [Everything](https://www.voidtools.com).

Press the Windows key and type. The Start menu stays the same, only the search is replaced.

<img src="assets/screenshot.png" width="560" alt="WSR search window">

## Install

Download `WSR-Setup.exe` from [Releases](https://github.com/mirronake/WSR/releases/latest) and run it.
If Everything is missing, its official installer is downloaded, checked and run. Requires 64-bit Windows 11.

The official site of Everything is [voidtools.com](https://www.voidtools.com). It is unavailable to some users, so WSR takes the same unmodified installer from a [mirror on GitHub](https://github.com/mirronake/WSR/releases/tag/everything-1.4.1.1032) first and from voidtools.com if the mirror fails.

## Shortcuts

| Keys | Action |
|---|---|
| `Enter` | Open |
| `Ctrl+Enter` | Show in File Explorer |
| `Ctrl+Shift+Enter` | Run as administrator |
| `Ctrl+C` | Copy path |
| `Alt+Enter` | Properties |
| `Tab` | Next category |
| `Ctrl+E` | Open in Everything |

Everything syntax works too: `ext:pdf`, `size:>1gb`, `report|invoice`.

## Privacy

Queries never leave the computer. WSR goes online only to download Everything during setup and to update itself.
Updates are signed and can be turned off. Error reports are sent only by you.

## Build

Rust 1.91+ and Visual Studio Build Tools with the Windows SDK.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\release.ps1
```

## License

[GPL-3.0](LICENSE). Not affiliated with voidtools or Microsoft.
