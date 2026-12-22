#!/usr/bin/env python3
"""A tiny Kordus bot. Run it with:

    kordus-cli bot --room robots --prefix ! --exec "python3 dice_bot.py"

kordus-cli writes one JSON event per line to our stdin, and we write one JSON
command per line to stdout. That's the whole protocol.
"""
import json
import random
import sys


def do(**cmd):
    print(json.dumps(cmd), flush=True)


for line in sys.stdin:
    ev = json.loads(line)

    if ev["type"] == "ready":
        print(f"logged in as {ev['me']['name']}", file=sys.stderr)

    elif ev["type"] == "command":
        name, args = ev["name"], ev["args"]
        who = ev["author"]["name"]

        if name == "ping":
            do(op="reply", to=ev["id"], text="pong")

        elif name == "roll":
            # !roll 2d6
            try:
                n, sides = (args[0] if args else "1d6").lower().split("d")
                n, sides = max(1, min(int(n or 1), 20)), max(2, min(int(sides), 1000))
            except ValueError:
                do(op="reply", to=ev["id"], text="try !roll 2d6")
                continue
            rolls = [random.randint(1, sides) for _ in range(n)]
            do(op="send", text=f"{who} rolled {' + '.join(map(str, rolls))} = {sum(rolls)}")

        elif name == "8ball":
            do(op="reply", to=ev["id"], text=random.choice(["yes", "no", "maybe", "ask again later"]))

        elif name == "help":
            do(op="send", text="commands: !ping, !roll 2d6, !8ball question")

    elif ev["type"] == "error":
        print("kordus-cli says:", ev["error"], file=sys.stderr)
