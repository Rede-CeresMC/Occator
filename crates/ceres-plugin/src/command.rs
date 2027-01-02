//! Commands with typed parameters.

use crate::*;

/// A command: name, aliases, permission and the ways of using it. The game shows the parameters
/// while the player types, and the server refuses what does not fit before the plugin sees it.
///
/// ```ignore
/// Command::new("clan", "Your clan")
///     .alias("c")
///     .form(&[Param::word("create"), Param::text("name")])
///     .form(&[Param::word("invite"), Param::player("player")])
///     .register();
/// ```
///
/// `on_command` gets one argument per parameter (three for a position), always with the main name.
#[derive(Debug, Clone)]
#[must_use = "call .register()"]
pub struct Command(Value);

impl Command {
    pub fn new(name: &str, description: &str) -> Self {
        Command(json!({"op": "register_command", "name": name, "description": description, "aliases": [], "forms": []}))
    }

    /// Another name for it.
    pub fn alias(mut self, name: &str) -> Self {
        self.push("aliases", json!(name));
        self
    }

    /// Only players with this permission see and use it. With `a|b`, one of them is enough.
    pub fn permission(mut self, node: &str) -> Self {
        self.0["permission"] = json!(node);
        self
    }

    /// The forms only help who types: `on_command` gets the words as they are ("two words" between quotes
    /// count as one), and it is the plugin that checks them. For languages of their own, like
    /// `/set 50%stone,dirt`. A name that starts with `/` is typed with two: `//set`.
    pub fn free(mut self) -> Self {
        self.0["free"] = json!(true);
        self
    }

    /// Takes the place of a built-in command with the same name (`/list`, `/help`...).
    pub fn replace_builtin(mut self) -> Self {
        self.0["replace"] = json!(true);
        self
    }

    /// One way of using it. The first that fits what was typed is the one that counts.
    pub fn form(mut self, params: &[Param]) -> Self {
        self.push("forms", params.iter().map(|p| p.0.clone()).collect());
        self
    }

    /// Err: a bad name, or parameters in an impossible order.
    pub fn register(self) -> Result<(), String> {
        try_call(self.0).map(|_| ())
    }

    fn push(&mut self, key: &str, v: Value) {
        if let Some(a) = self.0[key].as_array_mut() {
            a.push(v);
        }
    }
}

/// One parameter of a [`Command`].
#[derive(Debug, Clone)]
pub struct Param(Value);

impl Param {
    fn of(name: &str, kind: &str) -> Self {
        Param(json!({"name": name, "type": kind}))
    }
    /// A whole number.
    pub fn int(name: &str) -> Self {
        Self::of(name, "int")
    }
    pub fn float(name: &str) -> Self {
        Self::of(name, "float")
    }
    /// A player online, completed by the game; arrives with the exact name, also when a disguise
    /// ([`crate::Player::set_list_name`]) was typed. The other kinds arrive as typed.
    pub fn player(name: &str) -> Self {
        Self::of(name, "player")
    }
    /// x y z, `~` allowed; arrives as three arguments, already absolute.
    pub fn position(name: &str) -> Self {
        Self::of(name, "position")
    }
    /// One word, or several between quotes.
    pub fn text(name: &str) -> Self {
        Self::of(name, "text")
    }
    /// The rest of the line. Only as the last one.
    pub fn message(name: &str) -> Self {
        Self::of(name, "message")
    }
    /// One of these.
    pub fn choice(name: &str, options: &[&str]) -> Self {
        Param(json!({"name": name, "type": "choice", "options": options}))
    }
    /// A fixed word (a subcommand).
    pub fn word(word: &str) -> Self {
        Self::choice(word, &[word])
    }
    /// May be left out. The ones after it must be optional too.
    pub fn optional(mut self) -> Self {
        self.0["optional"] = json!(true);
        self
    }
}
