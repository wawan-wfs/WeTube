"""Local source-contract checks only; Inno/Pascal execution needs Windows CI."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ISS = (ROOT / 'installer/wetube.iss').read_text(encoding='utf-8')
SETUP = dict(re.findall(r'^([A-Za-z][A-Za-z0-9]*)=(.*)$', ISS.split('[Setup]', 1)[1].split('[Files]', 1)[0], re.M))
CODE = ISS.split('[Code]', 1)[1]


class InstallationContract(unittest.TestCase):
    def test_suite_namespace(self):
        self.assertEqual(SETUP['DefaultDirName'], r'{localappdata}\Programs\WFS Project\WeTube Desktop')
        self.assertEqual(SETUP['DefaultGroupName'], r'WFS Project\WeTube Desktop')
        self.assertEqual(SETUP['PrivilegesRequired'], 'lowest')
        self.assertEqual(SETUP['AllowRootDirectory'], 'no')
        self.assertEqual(SETUP['AllowUNCPath'], 'no')
        self.assertEqual(SETUP['AllowNetworkDrive'], 'no')

    def test_stable_upgrade_identity(self):
        self.assertEqual(SETUP['AppId'], '{{0F9A10D4-4D59-4CB5-9299-A6984FCF4AC0}')
        self.assertEqual(SETUP['UsePreviousAppDir'], 'yes')
        self.assertEqual(SETUP['RestartApplications'], 'no')
        self.assertIn("RegQueryStringValue(HKCU, UninstallKey, 'InstallLocation', Previous)", CODE)
        self.assertIn('CompareText(Dest, NormalizeDir(Previous)) <> 0', CODE)
        self.assertIn('HasDirectoryContents(Dest)', CODE)

    def test_destination_gate_precedes_runtime(self):
        prepare = CODE.split('function PrepareToInstall', 1)[1]
        self.assertLess(prepare.index('DestinationError()'), prepare.index('DownloadTemporaryFile('))
        self.assertIn("CompareText(ExtractFileName(Dest), 'WFS Project') = 0", CODE)
        self.assertIn("CompareText(ExtractFileName(ExtractFileDir(Dest)), 'WFS Project') <> 0", CODE)

    def test_pinned_runtime_verified_before_reuse(self):
        self.assertIn("ArchiveSHA = '273c079b11ea5575822f972756f4c9a71149a5c10130353abeb8586738938452'", CODE)
        self.assertIn("DllSHA = '88504ee5560942a955405e99dfb5971368e4cf851321f36565bf2a667271db1b'", CODE)
        reuse = CODE.split('InstalledDll :=', 1)[1].split('DownloadTemporaryFile', 1)[0]
        self.assertLess(reuse.index('GetSHA256OfFile(InstalledDll)'), reuse.index('FileCopy('))
        self.assertLess(reuse.index('GetSHA256OfFile(DllPath)'), reuse.index('reused verified'))
        self.assertIn("GetSHA256OfFile(ArchivePath)", CODE)
        self.assertIn("GetSHA256OfFile(DllPath)", CODE.split('DownloadTemporaryFile',1)[1])

    def test_no_recursive_parent_or_profile_deletion(self):
        self.assertNotIn('[UninstallDelete]', ISS)
        self.assertNotIn('[InstallDelete]', ISS)
        self.assertNotIn('DelTree(', CODE)
        self.assertNotIn('RegDeleteKeyIncludingSubkeys', CODE)
        files = ISS.split('[Files]', 1)[1].split('[Icons]', 1)[0]
        for line in files.splitlines():
            if line.startswith('Source:'):
                self.assertRegex(line, r'DestDir: "\{app\}(?:\\licenses)?"')
        self.assertIn('d = base.join("WeTubeDesktopNative")', (ROOT/'src/store.rs').read_text())

    def test_reparse_points_checked_before_registry_or_runtime(self):
        self.assertIn("GetFileAttributesW@kernel32.dll stdcall", CODE)
        self.assertIn("(Attr and $400) <> 0", CODE)
        self.assertIn("Parent := ExtractFileDir(Current)", CODE)
        policy = CODE.split('function DestinationError()', 1)[1]
        self.assertLess(policy.index('not SafePath(Dest)'), policy.index('RegKeyExists(HKCU, UninstallKey)'))
        for target in (r"\wetube.exe", r"\libmpv-2.dll", r"\licenses", r"\unins000.exe", r"\unins000.dat"):
            self.assertIn("SafePath(Dest + '" + target + "')", CODE)

    def test_shortcut_and_optional_launch(self):
        self.assertIn(r'{group}\WeTube Desktop', ISS)
        self.assertIn(r'{group}\Uninstall WeTube Desktop', ISS)
        self.assertIn('postinstall nowait skipifsilent unchecked', ISS)
        self.assertIn('WorkingDir: "{app}"', ISS)
        self.assertEqual(SETUP['AppPublisher'], 'WFS Project')
        self.assertIn('WeTube Desktop by WFS Project', ISS)

if __name__ == '__main__':
    unittest.main(verbosity=2)
