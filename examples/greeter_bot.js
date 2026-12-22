// A tiny Kordus bot in Node.js. Run it with:
//
//   kordus-cli bot --room robots --prefix ! --exec "node greeter_bot.js"
//
// Events arrive as JSON lines on stdin, commands go out as JSON lines on stdout.
const readline = require("readline");

const send = (cmd) => process.stdout.write(JSON.stringify(cmd) + "\n");
const greeted = new Set();

readline.createInterface({ input: process.stdin }).on("line", (line) => {
  const ev = JSON.parse(line);

  // Say hi to anyone who pings the bot, once.
  if (ev.type === "chat" && ev.mentions_me && !greeted.has(ev.author.id)) {
    greeted.add(ev.author.id);
    send({ op: "reply", to: ev.id, text: `hi ${ev.author.name}! try !users` });
  }

  if (ev.type === "command" && ev.name === "users") {
    send({ op: "users", ref: "who" }); // the answer comes back as a "users" event
  }

  if (ev.type === "users" && ev.ref === "who") {
    const names = ev.users.map((u) => u.name).join(", ") || "nobody";
    send({ op: "send", text: `here right now: ${names}` });
  }
});
