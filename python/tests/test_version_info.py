"""version_info 模組單元測試：驗證 Python / ESP32 / 遊戲 UI 插件版本解析與邊界條件。"""
import json
import sys
import tempfile
import unittest
from pathlib import Path

PYTHON_DIR = Path(__file__).resolve().parent.parent
if str(PYTHON_DIR) not in sys.path:
    sys.path.insert(0, str(PYTHON_DIR))

import version_info


class TestVersionInfo(unittest.TestCase):
    def test_parse_toc_text_extracts_fields(self):
        toc = (
            '## Interface: 120107, 120105\n'
            '## Title: ESP32 Assist\n'
            '## Version: 4.4\n'
            '## Notes: test\n'
        )
        parsed = version_info.parse_toc_text(toc)
        self.assertEqual(parsed['version'], '4.4')
        self.assertEqual(parsed['interface'], '120107, 120105')
        self.assertEqual(parsed['title'], 'ESP32 Assist')

    def test_parse_toc_text_rejects_non_string(self):
        with self.assertRaises(TypeError):
            version_info.parse_toc_text(None)  # type: ignore[arg-type]

    def test_get_esp32_info_missing_build_reports_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'esp32-uac-fishing' / 'main').mkdir(parents=True)
            info = version_info.get_esp32_info(repo_root=root)
            self.assertFalse(info['built'])
            self.assertIsNotNone(info['error'])

    def test_get_esp32_info_reads_project_description_and_lcd_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fw_main = root / 'esp32-uac-fishing' / 'main'
            fw_build = root / 'esp32-uac-fishing' / 'build'
            fw_main.mkdir(parents=True)
            fw_build.mkdir(parents=True)
            (fw_main / 'wifi_udp.c').write_text(
                'cJSON_AddNumberToObject(resp, "lcd_version", 3);\n',
                encoding='utf-8',
            )
            (fw_build / 'project_description.json').write_text(
                json.dumps({
                    'project_name': 'esp32_uac_fishing',
                    'project_version': 'abc1234',
                    'target': 'esp32s3',
                    'idf_path': 'C:/Espressif/frameworks/esp-idf-v5.5.5',
                }),
                encoding='utf-8',
            )
            (fw_build / 'esp32_uac_fishing.bin').write_bytes(b'bin')

            info = version_info.get_esp32_info(repo_root=root)
            self.assertTrue(info['built'])
            self.assertEqual(info['firmware_version'], 'abc1234')
            self.assertEqual(info['idf_version'], 'esp-idf-v5.5.5')
            self.assertEqual(info['lcd_version'], 3)
            self.assertNotEqual(info['bin_built_at'], '尚未建置')
            self.assertIsNone(info['error'])

    def test_get_addon_info_compares_repo_and_installed_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            repo_addon = root / 'wow-addon' / 'ESP32AssistBlocks'
            repo_addon.mkdir(parents=True)
            (repo_addon / 'ESP32AssistBlocks.toc').write_text(
                '## Interface: 120107\n## Version: 4.4\n',
                encoding='utf-8',
            )
            wow_dir = root / 'WoW'
            inst_dir = wow_dir / '_retail_' / 'Interface' / 'AddOns' / 'ESP32AssistBlocks'
            inst_dir.mkdir(parents=True)
            (inst_dir / 'ESP32AssistBlocks.toc').write_text(
                '## Interface: 120107\n## Version: 4.3\n',
                encoding='utf-8',
            )

            info = version_info.get_addon_info(repo_root=root, extra_wow_roots=(str(wow_dir),))
            self.assertEqual(info['repo_version'], '4.4')
            retail = [x for x in info['installed'] if x['path'].startswith(str(wow_dir))]
            self.assertEqual(len(retail), 1)
            self.assertFalse(retail[0]['matched'])

    def test_format_version_summary_contains_all_sections(self):
        snapshot = version_info.collect_all_versions()
        text = version_info.format_version_summary(snapshot)
        self.assertIn(f'v{version_info.APP_VERSION}', text)
        self.assertIn('ESP32 韌體', text)
        self.assertIn('遊戲 UI 插件', text)


if __name__ == '__main__':
    unittest.main()
