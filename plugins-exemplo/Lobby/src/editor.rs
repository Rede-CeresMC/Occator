//! `/lobby editar`: puts characters, texts, rankings and statues in the lobby from inside the game,
//! where the admin stands. It only changes `config.json` and builds everything again.

use crate::{Lobby, text};
use ceres_plugin::*;

/// (key in the config, name, fields: key, label, example)
type Kind = (&'static str, &'static str, &'static [(&'static str, &'static str, &'static str)]);

const KINDS: [Kind; 4] = [
    ("npcs", "Personagens", &[
        ("title", "Nome", "§l§bBED WARS"),
        ("subtitle", "Linha de baixo", "§eJogando: {online}"),
        ("mode", "Plugin do modo", "BedWars"),
        ("command", "Comando ao clicar", "bw jogar"),
        ("message", "Mensagem ao clicar (sem comando)", ""),
        ("type", "Entidade (vazio: uma pessoa)", "minecraft:villager_v2"),
        ("png", "PNG da skin da pessoa (vazio: a sua)", "guia.png"),
        ("scale", "Tamanho", "1"),
    ]),
    ("texts", "Textos", &[("text", "Texto (\\n quebra a linha; {online} e {online:BedWars} contam quem joga)", "§eBem-vindo!")]),
    ("tops", "Rankings", &[
        ("title", "Título", "§l§bBEDWARS §fTop Vitórias"),
        ("mode", "Plugin que sabe os números", "BedWars"),
        ("stat", "Número", "wins"),
        ("lines", "Quantos", "10"),
    ]),
    ("statues", "Estátuas dos melhores", &[
        ("mode", "Plugin que sabe os números", "BedWars"),
        ("stat", "Número", "wins"),
        ("rank", "Colocação", "1"),
        ("label", "O que é o número", "vitórias"),
        ("scale", "Tamanho", "1"),
    ]),
];
const NUMBERS: [&str; 3] = ["scale", "lines", "rank"];

fn round(v: f64) -> f64 {
    (v * 20.0).round() / 20.0
}

impl Lobby {
    fn list(&self, kind: usize) -> Vec<Value> {
        self.config[KINDS[kind].0].as_array().cloned().unwrap_or_default()
    }

    /// Writes the list back and builds the lobby again.
    fn keep(&mut self, kind: usize, list: Vec<Value>) {
        self.config[KINDS[kind].0] = Value::Array(list);
        self.save_and_rebuild();
    }

    pub fn save_and_rebuild(&mut self) {
        if let Err(e) = Storage::write_json("config.json", &self.config) {
            log(&e);
        }
        self.clear_all();
        self.spawn_all();
        self.refresh_npcs();
        self.refresh_tops();
        self.refresh_statues();
    }

    pub fn open_editor(&self, me: &Player) {
        if !self.is_here(me) {
            return me.send_message("§cVá até o lobby para editar.");
        }
        let form = KINDS.iter().enumerate().fold(Form::simple("Editar o lobby", "Tudo é posto onde você está, olhando para onde você olha."), |f, (k, kind)| {
            f.button(&format!("{}\n§8{} no lobby", kind.1, self.list(k).len()))
        });
        me.send_form("edit", &form.button("Nascer aqui\n§8ponto de entrada"));
    }

    fn open_list(&mut self, me: &Player, kind: usize) {
        let form = self.list(kind).iter().fold(Form::simple(KINDS[kind].1, "").button("§2Novo, aqui onde estou"), |f, v| {
            let name = KINDS[kind].2.iter().take(3).map(|k| text(&v[k.0])).filter(|t| !t.is_empty()).collect::<Vec<_>>();
            let name = name.first().cloned().unwrap_or_else(|| "?".into()).replace('\n', " ");
            let extra = v["rank"].as_f64().map(|r| format!(" {r}º {}", text(&v["stat"]))).unwrap_or_default();
            f.button(&format!("{name}§r§8{extra}\n§8{:.0}, {:.0}, {:.0}", v["pos"][0].as_f64().unwrap_or(0.0), v["pos"][1].as_f64().unwrap_or(0.0), v["pos"][2].as_f64().unwrap_or(0.0)))
        });
        me.send_form("edit_list", &form.data(json!([kind, null, self.list(kind).len()])));
    }

    fn open_fields(&self, me: &Player, kind: usize, item: Option<usize>) {
        let now = item.and_then(|i| self.list(kind).get(i).cloned()).unwrap_or(Value::Null);
        let form = KINDS[kind].2.iter().fold(Form::custom(KINDS[kind].1), |f, (key, label, example)| {
            let v = &now[*key];
            let shown = v.as_str().map(|s| s.replace('\n', "\\n")).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() });
            f.input(label, example, &shown)
        });
        me.send_form("edit_fields", &form.data(json!([kind, item, self.list(kind).len()])));
    }

    fn place(me: &Player, kind: usize, v: &mut Value) {
        let Some(i) = me.info() else { return };
        // what floats is read at the height of the eyes
        let up = if matches!(KINDS[kind].0, "texts" | "tops") { 1.8 } else { 0.0 };
        v["pos"] = json!([round(i.pos[0]), round(i.pos[1] + up), round(i.pos[2])]);
        v["yaw"] = json!((i.yaw as f64 / 2.5).round() * 2.5);
    }

    /// The answer of one of the forms of the editor; false: the form is not of the editor.
    pub fn editor_answer(&mut self, me: &Player, form: &str, response: &FormResponse) -> bool {
        if !form.starts_with("edit") {
            return false;
        }
        if !me.has_permission(crate::ADMIN) {
            return true;
        }
        // what the form is about came with it; someone else may have changed the list since
        let about = form_data();
        let at = about[0].as_u64().filter(|k| about[2] == self.list(*k as usize).len()).map(|k| (k as usize, about[1].as_u64().map(|i| i as usize)));
        if about.is_array() && at.is_none() && *response != FormResponse::Closed {
            me.send_message("§eO lobby mudou nesse meio-tempo. Abra o editor de novo.");
            return true;
        }
        match (form, response, at) {
            ("edit", FormResponse::Button(n), _) if (*n as usize) < KINDS.len() => self.open_list(me, *n as usize),
            ("edit", FormResponse::Button(_), _) => {
                let Some(i) = me.info() else { return true };
                self.config["spawn"] = json!([round(i.pos[0]), round(i.pos[1]), round(i.pos[2]), (i.yaw as f64 / 5.0).round() * 5.0]);
                self.save_and_rebuild();
                me.send_message("§aQuem entrar nasce aqui.");
            }
            ("edit_list", FormResponse::Button(0), Some((kind, _))) => self.open_fields(me, kind, None),
            ("edit_list", FormResponse::Button(n), Some((kind, _))) => {
                let about = json!([kind, *n - 1, self.list(kind).len()]);
                me.send_form("edit_item", &Form::simple(KINDS[kind].1, "").button("Mudar").button("Trazer para onde estou").button("Virar para onde olho").button("§cRemover").data(about));
            }
            ("edit_item", FormResponse::Button(n), Some((kind, Some(i)))) => {
                let mut list = self.list(kind);
                let Some(v) = list.get_mut(i) else { return true };
                match n {
                    0 => {
                        self.open_fields(me, kind, Some(i));
                        return true;
                    }
                    1 => Self::place(me, kind, v),
                    2 => {
                        let pos = v["pos"].clone();
                        Self::place(me, kind, v);
                        v["pos"] = pos;
                    }
                    _ => {
                        list.remove(i);
                    }
                }
                self.keep(kind, list);
                me.send_message("§aLobby atualizado.");
            }
            ("edit_fields", FormResponse::Custom(values), Some((kind, item))) => {
                let mut list = self.list(kind);
                let mut v = item.and_then(|i| list.get(i).cloned()).unwrap_or_else(|| json!({}));
                for ((key, ..), value) in KINDS[kind].2.iter().zip(values) {
                    let typed = value.as_str().unwrap_or_default().trim().replace("\\n", "\n");
                    v[*key] = if typed.is_empty() {
                        Value::Null
                    } else if NUMBERS.contains(key) {
                        let Ok(n) = typed.replace(',', ".").parse::<f64>() else {
                            me.send_message(&format!("§c\"{typed}\" não é um número."));
                            return true;
                        };
                        if n.fract() == 0.0 { json!(n as i64) } else { json!(n) }
                    } else {
                        json!(typed)
                    };
                }
                if let Some(o) = v.as_object_mut() {
                    o.retain(|_, x| !x.is_null());
                }
                if KINDS[kind].0 == "npcs" && v["type"].is_null() && v["png"].is_null() && v["skin"].is_null() {
                    let file = format!("npc_{}", now());
                    me.save_skin(&file);
                    v["skin"] = json!(file);
                }
                match item {
                    Some(i) if i < list.len() => list[i] = v,
                    _ => {
                        Self::place(me, kind, &mut v);
                        list.push(v);
                    }
                }
                self.keep(kind, list);
                me.send_message("§aLobby atualizado.");
            }
            _ => {}
        }
        true
    }
}
