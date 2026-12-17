"""Tiny Kordus bot on top of kordus-cli (run `kordus-cli login` once first).

Answers "!ping" with "pong" and "!roll" with a dice roll in the room it joins.
Usage: python echo_bot.py hall
"""
import json, random, subprocess, sys

room = sys.argv[1] if len(sys.argv) > 1 else "hall"
bot = subprocess.Popen(["kordus-cli", "bot", "--room", room],
                       stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
me = None

def send(obj):
    bot.stdin.write(json.dumps(obj) + "\n")
    bot.stdin.flush()

for line in bot.stdout:
    ev = json.loads(line)
    if ev["type"] == "ready":
        me = ev["me"]
        print("connected as", me)
    elif ev["type"] == "message":
        msg = ev["message"]
        user = msg.get("user") or {}
        if user.get("id") == me:
            continue
        text = msg.get("text", "").strip()
        if text == "!ping":
            send({"op": "send", "room": msg["room"], "text": "pong"})
        elif text == "!roll":
            send({"op": "send", "room": msg["room"], "text": f"rolled {random.randint(1, 6)}"})
