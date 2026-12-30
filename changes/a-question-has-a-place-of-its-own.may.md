- **A question beside any row has a place and a conversation of its own:** `co msg send <role>/research/<task>/<name> --ask` opens
  it. A free chat of the role goes there and answers, and the next question of that name goes on in the same conversation,
  or in a new one where that is long and its cache has ended. It ends with the row that has its name, else with its task. Where
  the whole role is at rest, the send says so. It is refused where `exchange.toml` names no chat of the role.
- **`co shape ask … --to architect`** sends a shape there, or to the role where `exchange.toml` names no architect. It takes no member's name any more.
- **The name of a research has letters, digits, `.`, `-` and `_` of ASCII, and at most 64 signs.** One that differs only in case
  from a row or a research that is known is refused with the known one.
- **Whoever asks at a research is not sent there to answer,** while the role has another member whose chat could come.
