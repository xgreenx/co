//! co-messages' suite: the message log and what the daemon's mailroom folds from it, each route as it is served, and
//! the daemon's socket, driven through the crate's public types. The descriptor limit's test and the walk over real
//! processes are programs of their own, beside this folder: the first lowers a limit of its whole process, the second
//! starts copies of its binary.

mod answer;
mod button;
mod button_list;
mod buttons;
mod change;
mod decisions;
mod door;
mod due;
mod files;
mod fixed;
mod folds;
mod held;
mod import;
mod kept_staff;
mod mailroom;
mod meaning;
mod messages;
mod notices;
mod passkey;
mod press;
mod press_list;
mod press_routes;
mod prompt;
mod provider;
mod question;
mod question_owner;
mod queue;
mod reads;
mod received;
mod resolve;
mod restart;
mod ringing;
mod room;
mod send;
mod sender;
mod server;
mod session;
mod sign_in_desk;
mod signed_in;
mod stands;
mod taken;
mod traffic;
mod wait;
mod whoami;
mod wire;
mod word;
mod word_mail;
