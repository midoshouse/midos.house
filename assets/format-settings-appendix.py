#!/usr/bin/env python3

import sys

import json
import pathlib

rando_dir = pathlib.Path('/mnt/september-shared/git-stages/github.com/OoTRandomizer/OoT-Randomizer')
sys.path.append(str(rando_dir))
import SettingTypes
import SettingsList

with open(rando_dir / 'data' / 'settings_mapping.json', encoding='utf-8') as f:
    j = json.load(f)

with open(rando_dir / 'data' / 'presets_default.json', encoding='utf-8') as f:
    preset = json.load(f)['S10 Tournament']

fmt = 'horrorshow' if '--horrorshow' in sys.argv[1:] else 'markdown'
filename = 'settings.rs' if fmt == 'horrorshow' else 'settings.md'

#TODO skip settings that are hidden due to being disabled

with open(filename, 'w', encoding='utf-8') as f:
    for tab in j['Tabs']:
        if tab['name'] in ('general_tab', 'general_tab_web_patcher', 'cosmetics_tab', 'sfx_tab'):
            continue
        if tab['text']:
            if fmt == 'horrorshow':
                print(f'h3 : "{f'{tab['text']!r}'[1:-1]}";', file=f)
            else:
                print(f'### {tab['text']}', file=f)
        for section in tab['sections']:
            if section['text']:
                if fmt == 'horrorshow':
                    print(f'h4 : "{f'{section['text']!r}'[1:-1]}";', file=f)
                else:
                    print(f'#### {section['text']}', file=f)
            if fmt == 'horrorshow' and any(SettingsList.SettingInfos.setting_infos[setting_name].shared for setting_name in section['settings']):
                print('ul {', file=f)
            for setting_name in section['settings']:
                setting = SettingsList.SettingInfos.setting_infos[setting_name]
                if setting.shared:
                    value = preset[setting_name]
                    if isinstance(setting, SettingTypes.Checkbutton):
                        value = 'Enabled' if value else 'Disabled'
                    elif isinstance(setting, SettingTypes.Combobox):
                        value = setting.choices[value]
                    elif isinstance(setting, SettingTypes.MultipleSelect):
                        if all(elt in value for elt in setting.choices):
                            value = 'All'
                        elif value:
                            value = ', '.join(name for elt, name in setting.choices.items() if elt in value)
                        else:
                            value = 'None'
                    elif isinstance(setting, SettingTypes.SearchBox):
                        if value:
                            for elt, name in setting.choices.items():
                                if elt in value:
                                    if fmt == 'horrorshow':
                                        print(f'    li : "{f'{name!r}'[1:-1]}";', file=f)
                                    else:
                                        print(f'- {name}', file=f)
                            continue
                        else:
                            value = 'None'
                    if fmt == 'horrorshow':
                        print(f'    li : "{f'{f'{setting.gui_text}: {value}'!r}'[1:-1]}";', file=f)
                    else:
                        print(f'- {setting.gui_text}: {value}', file=f)
            if fmt == 'horrorshow' and any(SettingsList.SettingInfos.setting_infos[setting_name].shared for setting_name in section['settings']):
                print('}', file=f)
