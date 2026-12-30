- **A chat can go on with its next row in that row's own conversation.** `exchange.toml` names the members and what a new
  conversation begins as. Their chat then keeps the name of its conversation: the content of the one before goes to the
  store of conversations, where whoever takes that row next finds it, and the content of the next one takes its place. A
  chat stays as it is while a turn or a command runs in it, for ten minutes after a person typed there, and while a
  person's stop stands. Without the file nothing changes.
- **A review goes on in its own conversation too.** With the switch on, `co pr take` ends the turn, and the reader goes on in
  the conversation of that review, or in a new one where it has none. Who wrote a part of the request may take the seat then
  while nobody else of the role is free: in a conversation that knows nothing but the review.
- **A conversation that no chat holds stays known:** `co usage` counts it once, and what a note rests on is found in it.
- **A person's stop ends with the conversation it was given in:** one from before the chat began its conversation holds
  the chat no more.
- **What a conversation cost stays with it:** `co usage` reads another file under the same name as another transcript, also where
  that one is longer.
