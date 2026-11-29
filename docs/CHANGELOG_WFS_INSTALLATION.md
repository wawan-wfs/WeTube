# WFS Project installation and upgrade checkpoint

- New program namespace `%LOCALAPPDATA%\Programs\WFS Project\WeTube Desktop`, WFS Project Start Menu group, optional launch/desktop shortcut, explicit install support URL and Windows 10 1803 minimum.
- Keep stable AppId and profile; validate safe child, prevent registered relocation, reject unregistered nonempty folders and verify pinned runtime before reuse/download. No recursive removal of parent or profile.
- Native Settings > About actual program/profile open/copy diagnostics; two portable tests; 81 total Rust tests PASS; six source-contract checks PASS; native all-targets typecheck PASS. Eight-report Windows acceptance includes default path, shortcuts, in-place reinstall, rejection and preservation. Windows candidate remains pending.
