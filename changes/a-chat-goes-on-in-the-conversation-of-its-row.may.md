- **A chat can go on with its next row in that row's own conversation.** `exchange.toml` names the members and what a new
  conversation begins as. Their chat then keeps the name of its conversation: the content of the one before goes to the
  store of conversations, where whoever takes that row next finds it, and the content of the next one takes its place. A
  chat stays as it is while a turn or a command runs in it, for ten minutes after a person typed there, and while a
  person's stop stands. Without the file nothing changes.
- **A row's conversation is that of who took it last:** one that another member ran before is not kept for it, and a line that
  tells what a conversation knows is taken from that conversation alone, for rows that its member took last. A conversation in
  the folder of another chat stays there.
- **A person's stop ends with the conversation it was given in:** one from before the daemon laid the conversation in the
  chat holds it no more.
- **`co usage` tells two conversations under one name apart:** another file there is another transcript, also where it is longer.
  One that lies in the store of conversations is not counted meanwhile.
