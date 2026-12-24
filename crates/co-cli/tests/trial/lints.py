"""Prints each finding of `cargo clippy --message-format=json` once: its lint, its place and its first line."""
import json
import sys

seen = set()
for line in open(sys.argv[1]):
    if not line.startswith("{"):
        continue
    said = json.loads(line)
    message = said.get("message")
    if said["reason"] != "compiler-message" or not message["code"]:
        continue
    for span in message["spans"]:
        if span["is_primary"]:
            seen.add((message["code"]["code"], span["file_name"], span["line_start"], message["message"][:110]))
for lint, file, at, text in sorted(seen):
    print(lint, f"{file}:{at}", text.replace("\n", " "), sep="\t")
