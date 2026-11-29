# WeTube Desktop by WFS Project — Windows installation and upgrade

## Clean installation
1. Use the installer for the exact commit that passed the complete Windows acceptance. Close any older WeTube instance. Windows x64 10 version 1803+ is required; the first installation needs internet and system tar.exe for the pinned upstream libmpv runtime. A suitable GPU driver is required.
2. Read the MIT attribution and separate runtime notice. No administrator rights are required for the default per-user installation.
3. Confirm the destination: `%LOCALAPPDATA%\Programs\WFS Project\WeTube Desktop`. The default Start Menu group is WFS Project\WeTube Desktop. Do not select the shared WFS Project parent. A new custom location must end in WFS Project\WeTube Desktop and be empty or absent.
4. Choose whether to create a desktop shortcut. Setup verifies the archive SHA-256, extracts only the pinned libmpv DLL, verifies its hash, and installs application files into the dedicated child.
5. Complete Setup, optionally launch WeTube, and check Settings > About to inspect the actual program folder, profile folder and video engine diagnostics.

## Upgrades and relocating an older copy
The AppId and wetube.exe name remain stable. An existing installation upgrades at its registered location, even if it predates the WFS Project folder layout. Inno keeps its uninstall log. Setup rejects a different destination while that copy is registered. A matching pinned installed DLL may be copied and rechecked instead of downloading it again. To relocate: close WeTube, back up the local profile and collections to a private location, uninstall WeTube via Windows Installed Apps, then run the accepted new installer and accept the new default. Do not manually move an installed executable or its uninstaller. The separate profile at `%APPDATA%\WeTubeDesktopNative` is not moved or removed by Setup; an explicitly configured portable/test profile remains separate. Old shortcuts from legacy upgrades may remain until uninstall of that installation.

## Uninstallation
Use Installed Apps or WFS Project > WeTube Desktop > Uninstall WeTube Desktop. Only application-owned files/shortcuts are removed; other WFS Project applications, the user profile and downloads are retained. Never delete the shared WFS Project directory recursively. Profile/backup deletion is a separate explicit user decision.

## Evidence and scope
The Windows job installs without /DIR override, verifies registry location and shortcut targets, rejects the parent and relocation, performs an actual same-folder reinstall and checks runtime reuse, then runs the existing renderer/motion/GUI/branding gates and verifies that uninstall preserves sibling and profile markers. Linux source-contract and Rust typechecks do not prove Inno Setup execution. No automatic release/deployment. Online provider access and clean Windows Vulkan remain separate acceptance.

## Directory redirection protection
The next installer rejects a destination, existing ancestor, or known managed file that is a Windows reparse point (junction or symbolic link). Choose a regular local directory instead; redirected enterprise profile paths may need an ordinary supported custom destination. Windows acceptance also requires a real junction fixture and matching rejection log. This check is defense in depth, not a guarantee against concurrent filesystem mutations.
