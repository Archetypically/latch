# TEMPORARY (wip branch only): a stand-in for SteelSeries GG with many presets.
import http.server, json, os, ssl, subprocess, threading
names = ["Flat", "Bass Boost", "Bass Boost: Heavy", "Footsteps", "FPS: Footsteps", "FPS: Footsteps and Reloads", "Overwatch 2", "Overwatch 2: Ultimates", "VALORANT", "Counter-Strike 2", "Apex Legends", "Call of Duty: Warzone", "Call of Duty: Black Ops 6", "Elden Ring", "Baldur's Gate 3", "Cyberpunk 2077", "Diablo IV", "Fortnite", "Minecraft", "League of Legends", "Dota 2", "Rocket League", "Rainbow Six Siege", "Escape from Tarkov", "Destiny 2", "Halo Infinite", "The Witcher 3: Wild Hunt", "Red Dead Redemption 2", "Grand Theft Auto V", "Starfield", "Helldivers 2", "Marvel Rivals", "Music: Punchy", "Music: Relaxed", "Voice Clarity", "Immersion", "Loudness", "Night Mode", "World of Warcraft", "Final Fantasy XIV", "Path of Exile 2", "Hunt: Showdown", "PUBG: Battlegrounds", "The Finals", "Deadlock", "Stardew Valley", "Hogwarts Legacy", "Smiley", "A preset with a very long name that cannot fit the list"]
configs = [{"id": str(i), "name": n, "virtualAudioDevice": "game"} for i, n in enumerate(names)]
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = {"/subApps": {"subApps": {"sonar": {"isEnabled": True, "isReady": True, "isRunning": True, "metadata": {"webServerAddress": "http://127.0.0.1:6402"}}}}, "/configs": configs, "/configs/selected": configs[:1]}.get(self.path)
        data = json.dumps(body).encode(); self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)
    def log_message(self, *a): pass
d = r"C:\ProgramData\SteelSeries\GG"; os.makedirs(d, exist_ok=True); os.chdir(d)
subprocess.run([r"C:\Program Files\Git\usr\bin\openssl.exe", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "k.pem", "-out", "c.pem", "-days", "2", "-subj", "/CN=localhost"], check=True)
https = http.server.ThreadingHTTPServer(("127.0.0.1", 6401), H)
c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain("c.pem", "k.pem"); https.socket = c.wrap_socket(https.socket, server_side=True)
threading.Thread(target=https.serve_forever, daemon=True).start()
open("coreProps.json", "w").write(json.dumps({"ggEncryptedAddress": "127.0.0.1:6401"}))
http.server.ThreadingHTTPServer(("127.0.0.1", 6402), H).serve_forever()
