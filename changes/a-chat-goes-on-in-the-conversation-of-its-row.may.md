- **A chat can go on with its next row in that row's own conversation.** `exchange.toml` names the members and what a new
  conversation begins as. Their chat then keeps the name of its conversation: the content of the one before goes to the
  store of conversations, where whoever takes that row next finds it, and the content of the next one takes its place. A
  chat stays as it is while a turn or a command other than `co msg wait` runs in it, for ten minutes after a person typed
  there, and while a person's stop stands. Without the file nothing changes.
- **A review goes on in its own conversation too.** With the switch on, `co pr take` ends the turn, and the reader goes on in
  the conversation of that review, or in a new one where it has none. Who wrote a part of the request is then called for the
  seat like any other member of the role, and reviews in a conversation that knows nothing but the review.
- **A row that you have still brings its conversation back:** `co take` of it again, while your chat runs the conversation of
  another one, ends the turn and goes on in its own.
- **A row's conversation is that of who took it last:** one that another member ran before is not kept for it, and a line that
  tells what a conversation knows is taken from that conversation alone, for rows that its member took last. A conversation in
  the folder of another chat stays there.
- **A conversation that knows a row is kept as that row's,** also where it began with a review: two members who reviewed one
  request each find their own again.
- **A member who is woken without a window works in the folder of its own chat,** also in a conversation that another member
  began.
- **A person's stop ends with the conversation it was given in:** one from before the daemon laid the conversation in the
  chat holds it no more.
- **`co usage` tells two conversations under one name apart:** another file there is another transcript, also where it is longer.
  One that no chat holds is counted once, and what a note rests on is found in it.
