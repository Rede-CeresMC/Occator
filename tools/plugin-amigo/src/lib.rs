//! Second plugin of tools/links_test.py: talks to the plugin Teste, which it depends on.

use ceres_plugin::*;

#[derive(Default)]
struct Amigo {
    at_start: String,
}

impl Plugin for Amigo {
    fn on_enable(&mut self) {
        // only works because `depend` puts Teste before
        self.at_start = format!("{:?}", call_plugin("Teste", "soma", json!({"a": 2, "b": 3})));
        register_command("amigo", "Conversa com outro plugin");
    }

    fn on_command(&mut self, player: &Player, _command: &str, args: &[String]) {
        let answer = match args.first().map(String::as_str) {
            Some("inicio") => self.at_start.clone(),
            Some("errado") => format!("{:?}", call_plugin("Teste", "nada", Value::Null)),
            Some("ninguem") => format!("{:?}", call_plugin("Fantasma", "soma", Value::Null)),
            Some("sorte") => {
                let mut seen = [0u32; 6];
                (0..6000).for_each(|_| seen[random(6) as usize] += 1);
                let mut cards: Vec<u32> = (0..52).collect();
                shuffle(&mut cards);
                let moved = cards.iter().enumerate().any(|(i, c)| i as u32 != *c);
                cards.sort();
                let fair = seen.iter().all(|n| (800..1200).contains(n)) && (0..100).all(|_| (0.0..1.0).contains(&random_f64()));
                format!("{} {}", fair && moved && cards == (0..52).collect::<Vec<_>>(), now())
            }
            _ => String::new(),
        };
        player.send_message(&format!("amigo {answer}"));
    }

    fn on_plugin_event(&mut self, from: &str, name: &str, data: &Value) {
        broadcast(&format!("amigo ouviu {from} {name} {data}"));
    }
}

ceres_plugin::plugin!(Amigo);
