//! The page of the guide on each software says what the assistant says: it is
//! written from the same texts. `SILENE_WRITE=1 cargo test --test guide`
//! writes it again.
#![allow(clippy::unwrap_used)]

use silene_model::Domain;
use silene_sources::{
    failure::Lang,
    guidance::{Step, guidance},
    software::{ALL, Software, Way},
};
use std::{fmt::Write, fs, path::Path};

const FRENCH: [&str; 12] = [
    "# Votre logiciel, pas à pas\n\n*[In English](../en/guide/software.md)*\n\nCe que l'assistant de Silene vous dira de faire, logiciel par logiciel. Les étapes reprennent les mots de ses propres écrans, vérifiés dans sa documentation ; un logiciel mis à jour peut les avoir changés. Votre logiciel n'est pas là ? Un export en tableau Excel ou CSV convient presque toujours.\n\n**« Le dossier que Silene surveille »** : à la question « Où est votre catalogue ? », choisissez **Un dossier de cet ordinateur** au lieu d'**Un fichier**. Silene reprend alors tout seul ce que vous y déposez. Quand Silene est sur un serveur, le choix s'appelle **Un dossier du serveur** : Silene n'y propose que les dossiers que la personne qui s'occupe du serveur lui a permis de lire, et écrit le message à lui envoyer s'il n'y en a pas encore.\n",
    "Bibliothèques",
    "Archives",
    "Musées",
    "Photothèques",
    "Tous les métiers",
    "Silene le lit directement, à l'adresse de votre catalogue public.",
    "Silene le lit directement, avec un compte ou une clé que vous créez pour lui.",
    "Silene le lit par un fichier exporté, ou par un accès que l'éditeur ouvre pour vous.",
    "Pour que Silene puisse le lire :",
    "Pour exporter un fichier :",
    "Documentation officielle",
];
const ENGLISH: [&str; 12] = [
    "# Your software, step by step\n\n*[En français](../../guide/logiciels.md)*\n\nWhat Silene's assistant will tell you to do, software by software. The steps use the words of its own screens, checked in its documentation; an updated software may have changed them. Yours is not here? An export as an Excel or CSV sheet nearly always works.\n\n**\"The folder Silene watches\"**: when asked where your catalogue is, choose **A folder on this computer** rather than **A file**. Silene then takes by itself whatever you drop there. When Silene is on a server, the choice is called **A folder on the server**: Silene only offers the folders that the person who looks after the server has let it read, and writes the message to send them if there is none yet.\n",
    "Libraries",
    "Archives",
    "Museums",
    "Photo libraries",
    "All trades",
    "Silene reads it directly, at the address of your public catalogue.",
    "Silene reads it directly, with an account or a key you create for it.",
    "Silene reads it from an exported file, or through an access the vendor opens for you.",
    "So that Silene can read it:",
    "To export a file:",
    "Official documentation",
];

fn steps(page: &mut String, title: &str, source: &str, steps: &[Step]) {
    let Some(first) = steps.first() else { return };
    writeln!(page, "\n{title}\n").unwrap();
    for (n, step) in steps.iter().enumerate() {
        writeln!(page, "{}. {}", n + 1, step.text).unwrap();
    }
    writeln!(page, "\n[{source}]({})", first.source).unwrap();
}

fn section(page: &mut String, software: &Software, lang: Lang, words: &[&str; 12]) {
    let told = guidance(Some(software), None, lang);
    let how = match software.way {
        Way::WithAccount(..) => words[7],
        Way::Closed if told.open.is_empty() => words[8],
        _ => words[6],
    };
    writeln!(page, "\n### {}\n\n{how}", software.name).unwrap();
    if told.open.is_empty() {
        writeln!(page, "\n{}", software.advice(lang)).unwrap();
    }
    steps(page, words[9], words[11], &told.open);
    steps(page, words[10], words[11], &told.export);
}

#[test]
fn the_guide_gives_the_steps_of_the_assistant() {
    let trades = [
        Some(Domain::Library),
        Some(Domain::Archive),
        Some(Domain::Museum),
        Some(Domain::Photo),
        None,
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    for (file, lang, words) in [
        ("guide/logiciels.md", Lang::Fr, FRENCH),
        ("en/guide/software.md", Lang::En, ENGLISH),
    ] {
        let mut page = words[0].to_owned();
        for (trade, title) in trades.iter().zip(&words[1..6]) {
            writeln!(page, "\n## {title}").unwrap();
            for software in ALL.iter().filter(|s| s.domain == *trade) {
                section(&mut page, software, lang, &words);
            }
        }
        let path = root.join(file);
        if std::env::var_os("SILENE_WRITE").is_some() {
            fs::write(&path, &page).unwrap();
        }
        let written = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            written.replace("\r\n", "\n") == page,
            "{file} is out of date"
        );
    }
}
