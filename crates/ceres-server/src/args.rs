//! What comes after `occator` on the command line.

use crate::console::Look;
use crate::lang::tr;
use std::path::PathBuf;

#[derive(Default)]
pub struct Args {
    pub look: Option<Look>,
    pub folder: Option<PathBuf>,
    /// `check-maps [folder of worlds]`: which saved blocks this version does not have
    pub maps: Option<PathBuf>,
}

fn help() -> String {
    tr!(
        "Occator, servidor de Minecraft: Bedrock Edition

  occator                     abre o servidor desta pasta, com o painel
  occator --simples           abre com o console colorido, sem o painel
  occator --linhas            só as linhas, como num arquivo
  occator --pasta <pasta>     usa outra pasta para o servidor
  occator check-maps [pasta]  confere os blocos dos mapas de worlds
  occator --version           mostra a versão",
        "Occator, Minecraft: Bedrock Edition server

  occator                     opens the server of this folder, with the panel
  occator --simple            opens with the coloured console, without the panel
  occator --lines             only the lines, as in a file
  occator --folder <folder>   uses another folder for the server
  occator check-maps [folder] checks the blocks of the maps in worlds
  occator --version           shows the version"
    )
}

pub fn parse(mut list: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut args = Args::default();
    while let Some(a) = list.next() {
        match a.as_str() {
            "--painel" | "--panel" => args.look = Some(Look::Panel),
            "--simples" | "--simple" => args.look = Some(Look::Simple),
            "--linhas" | "--lines" => args.look = Some(Look::Lines),
            "--pasta" | "--folder" => {
                let dir = list.next().ok_or_else(|| tr!("{a} pede o nome da pasta", "{a} needs a folder"))?;
                args.folder = Some(dir.into());
            }
            "check-maps" => args.maps = Some(list.next().unwrap_or_else(|| "worlds".into()).into()),
            _ => return Err(tr!("não conheço {a}", "{a} is unknown")),
        }
    }
    Ok(args)
}

/// The ones of this run. Help and version are answered here.
pub fn read() -> Args {
    let list: Vec<String> = std::env::args().skip(1).collect();
    if list.iter().any(|a| matches!(a.as_str(), "--help" | "-h" | "--ajuda" | "help" | "ajuda")) {
        std::println!("{}", help());
        std::process::exit(0);
    }
    if list.iter().any(|a| matches!(a.as_str(), "--version" | "-V" | "--versao")) {
        std::println!("Occator {} (Bedrock {})", env!("CARGO_PKG_VERSION"), ceres_protocol::compat::VERSIONS);
        std::process::exit(0);
    }
    parse(list.into_iter()).unwrap_or_else(|e| {
        std::eprintln!("{e}\n\n{}", help());
        std::process::exit(2);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let of = |s: &str| parse(s.split_whitespace().map(String::from));
        let a = of("--simples --pasta /srv/mc").unwrap();
        assert_eq!((a.look, a.folder), (Some(Look::Simple), Some("/srv/mc".into())));
        assert_eq!(of("check-maps").unwrap().maps, Some("worlds".into()));
        assert!(of("--pasta").is_err() && of("--nada").is_err());
    }
}
