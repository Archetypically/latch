# TEMPORARY (wip branch only): stand-in store records and games for the tour.
import os, struct, json, hashlib, shutil, sys, winreg
S = sys.argv[1]  # folder with <style>.exe files
R = r'C:\fake'
shutil.rmtree(R, ignore_errors=True)
def put(p, data=None, style=None):
    p = os.path.join(R, p); os.makedirs(os.path.dirname(p), exist_ok=True)
    if style: shutil.copy(os.path.join(S, style + '.exe'), p)
    else: open(p, 'wb').write(data or b'x')
def kv(t, keys):
    o = b''
    for k, v in t:
        kb = struct.pack('<I', keys.setdefault(k, len(keys)))
        if isinstance(v, list): o += b'\0' + kb + kv(v, keys)
        else: o += b'\1' + kb + v.encode() + b'\0'
    return o + b'\x08'
games = {
 1245620: ('ELDEN RING', 'ELDEN RING', 'Game\\start_protected_game.exe', [('Game/start_protected_game.exe','gem'), ('Game/eldenring.exe','orb')]),
 1086940: ("Baldur's Gate 3", 'Baldurs Gate 3', 'Launcher\\LariLauncher.exe', [('Launcher/LariLauncher.exe','navy'), ('bin/bg3.exe','tile'), ('bin/bg3_dx11.exe','tile')]),
 1145350: ('Hades II', 'Hades II', 'Ship\\Hades2.exe', [('Ship/Hades2.exe','gem')]),
 2322010: ('God of War Ragnar\u00f6k', 'GoWR', 'GoWR.exe', [('GoWR.exe','navy')]),
 413150: ('Stardew Valley', 'Stardew Valley', 'Stardew Valley.exe', [('Stardew Valley.exe','gem')]),
 367520: ('Hollow Knight', 'Hollow Knight', 'hollow_knight.exe', [('hollow_knight.exe','white')]),
 620: ('Portal 2', 'Portal 2', 'portal2.exe', [('portal2.exe','orb')]),
 1190970: ('House Flipper 2 and a very long title that will not fit in the row', 'HF2', 'HouseFlipper2.exe', [('HouseFlipper2.exe','tile')]),
}
C = 'Library/steamapps/'
for i, (name, d, launch, files) in games.items():
    put(C + f'appmanifest_{i}.acf', f'"AppState"\n{{\n"appid" "{i}"\n"name" "{name}"\n"StateFlags" "4"\n"installdir" "{d}"\n}}'.encode())
    for f, style in files: put(C + 'common/' + d + '/' + f, style=style)
put(C + 'common/ELDEN RING/Game/EasyAntiCheat/Settings.json', b'{"title":"ELDEN RING","executable":"eldenring.exe"}')
put(C + 'appmanifest_1.acf', b'"AppState" { "appid" "1" "name" "cut off')
put('Steam/steamapps/libraryfolders.vdf', '"libraryfolders" {{ "0" {{ "path" "C:\\\\fake\\\\Steam" }} "1" {{ "path" "C:\\\\fake\\\\Library" }} }}'.format().encode())
def shard(h):
    M = 0xffffffff
    h ^= h >> 16; h = h * 0x85EBCA6B & M; h ^= h >> 13; h = h * 0xC2B2AE35 & M; return (h ^ h >> 16) & 255
for s in range(256):
    keys, idx, data, mine = {}, b'', b'', [i for i in games if shard(i) == s]
    for i in mine:
        d = b'h' * 20 + kv([('appinfo', [('common', [('type', 'game')]), ('config', [('launch', [('0', [('executable', games[i][2]), ('config', [('oslist', 'windows')])])])])])], keys)
        idx += struct.pack('<IIII', i, len(data), len(d), 4) + b'rest'; data += d
    st = b''.join(k.encode() + b'\0' for k in keys)
    put('Steam/appcache/appinfo/appinfo_%02x.vdf' % s, struct.pack('<11I', 0x0756442A, 1, s, 256, len(mine), len(idx), len(keys), len(st), len(data), 0, 0) + idx + st + data)
with winreg.CreateKey(winreg.HKEY_CURRENT_USER, r'Software\Valve\Steam') as k: winreg.SetValueEx(k, 'SteamPath', 0, winreg.REG_SZ, 'c:/fake/steam')
def vi(n):
    o = b''
    while True:
        b = n & 127; n >>= 7; o += bytes([b | (128 if n else 0)])
        if not n: return o
def m(t, b): b = b.encode() if isinstance(b, str) else b; return vi(t << 3 | 2) + vi(len(b)) + b
def prod(uid, code, path): return m(1, m(1, uid) + m(2, code) + m(3, m(1, path)) + m(4, m(1, b'\x08\x01\x10\x01')))
put('bnet/Overwatch/_retail_/Overwatch.exe', style='orb'); put('bnet/Overwatch/Overwatch Launcher.exe', style='orb')
put('bnet/Diablo IV/Diablo IV.exe', style='navy'); put('bnet/Diablo IV/Diablo IV Launcher.exe', style='navy')
os.makedirs(r'C:\ProgramData\Battle.net\Agent', exist_ok=True)
open(r'C:\ProgramData\Battle.net\Agent\product.db', 'wb').write(prod('agent', 'agent', 'C:/x') + prod('prometheus', 'pro', 'C:/fake/bnet/Overwatch') + prod('fenris', 'fenris', 'C:/fake/bnet/Diablo IV'))
B = 'FortniteGame/Binaries/Win64/'
for f in ('FortniteBootstrapper', 'FortniteLauncher', 'FortniteClient-Win64-Shipping', 'FortniteClient-Win64-Shipping_BE', 'FortniteClient-Win64-Shipping_EAC_EOS', 'UnrealEditorFortnite-Win64-Shipping'):
    put('epic/Fortnite/' + B + f + '.exe', style='tile')
for n in range(11000): put('epic/Fortnite/Engine/Content/Slate/f%d.uasset' % n)
put('epic/RocketRally/Binaries/Win64/RocketRally.exe', style='orb'); put('epic/Unpacking/partial.txt')
if sys.argv[2] == 'new':
    D = os.path.join(os.environ['LOCALAPPDATA'], 'com.epicgames.eglv2'); os.makedirs(D + r'\cache\prod', exist_ok=True)
    def rec(id, dir, item, exe, complete=True, **more): return dict(installationId=id * 32, complete=complete, dir=dir, platform='Windows', namespace='made-up', itemId=item, artifactId=item, tags=['', 'Startup'], sidecar=dict(revision=0), launchCommand='', launchExecutable=exe, writtenAt='2026-12-28T00:00:00Z', **more)
    F = r'C:\fake\epic\Fortnite'
    lines = [dict(version=1, writtenAt='2026-12-28T00:00:00Z', entries=0),
      rec('A', F, 'item-a', B + 'FortniteBootstrapper.exe', version='43'),
      rec('B', F, 'item-b', '', version='43', parentInstallationId='A' * 32),
      rec('C', r'C:\fake\epic\RocketRally', 'item-c', 'Binaries/Win64/RocketRally.exe', version='1'),
      rec('D', r'C:\fake\epic\Unpacking', 'item-d', 'Game.exe', False, pendingVersion='1'),
      rec('E', r'C:\fake\epic\Removed', 'item-e', 'Game.exe', version='1'),
      dict(installationId='E' * 32, writtenAt='2026-12-28T00:00:00Z', deleted=True),
      rec('A', F, 'item-a', B + 'FortniteBootstrapper.exe', False, version='43', pendingVersion='44')]
    open(D + r'\installations.jsonl', 'w').write('\n'.join(map(json.dumps, lines)) + '\n')
    json.dump(dict(items={'item-a': dict(item=dict(title='Fortnite', categories=[dict(path='games')]))}), open(D + r'\cache\prod\catalog-cache.json', 'w'))
else:
    M = r'C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests'; os.makedirs(M, exist_ok=True)
    json.dump(dict(DisplayName='Fortnite', InstallLocation=r'C:\fake/epic/Fortnite', LaunchExecutable=B + 'FortniteLauncher.exe', AppName='Fortnite', MainGameAppName='Fortnite_Studio', AppCategories=['games']), open(M + r'\a.item', 'w'))
    json.dump(dict(DisplayName='Unreal Editor for Fortnite', InstallLocation=r'C:\fake/epic/Fortnite', LaunchExecutable=B + 'UnrealEditorFortnite-Win64-Shipping.exe', AppName='Fortnite_Studio', MainGameAppName='Fortnite_Studio'), open(M + r'\b.item', 'w'))
put('gog/The Witcher 3/bin/x64/witcher3.exe', style='black'); put('gog/The Witcher 3/REDprelauncher.exe', style='black')
put('gog/The Witcher 3/goggame-1495134320.info', json.dumps(dict(playTasks=[dict(category='launcher', isPrimary=True, path='REDprelauncher.exe'), dict(category='game', path=r'bin\x64\witcher3.exe')])).encode())
with winreg.CreateKey(winreg.HKEY_LOCAL_MACHINE, r'SOFTWARE\WOW6432Node\GOG.com\Games\1495134320') as k:
    for n, v in dict(gameName='The Witcher 3: Wild Hunt', path=r'C:\fake\gog\The Witcher 3', exe=r'C:\fake\gog\The Witcher 3\REDprelauncher.exe').items(): winreg.SetValueEx(k, n, 0, winreg.REG_SZ, v)
open('C:\\.GamingRoot', 'wb').write(b'RGBX' + struct.pack('<I', 1) + r'fake\XboxGames'.encode('utf-16le') + b'\0\0')
put('XboxGames/Forza Horizon 5/Content/ForzaHorizon5.exe', style='gem'); put('XboxGames/Forza Horizon 5/Content/gamelaunchhelper.exe', style='gem')
put('XboxGames/Forza Horizon 5/Content/MicrosoftGame.config', b'<Game><ExecutableList><Executable Name="ForzaHorizon5.exe" TargetDeviceFamily="PC"/></ExecutableList><ShellVisuals DefaultDisplayName="Forza Horizon 5"/></Game>')
