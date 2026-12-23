# Conventions de code

- **Commentaires, noms et messages de commit en anglais**, comme le code ; la documentation de `docs/` en français. Commentaires rares : une contrainte que le code ne montre pas.
- **Aucune chaîne visible en dur** dans une page : tout texte d'interface existe en français et en anglais.
- **Dépendance** : une crate est ajoutée si l'écrire nous-mêmes serait plus risqué. Sa licence doit être compatible avec Apache-2.0 (pas de GPL, ni de MPL modifiée).
- **`unsafe` interdit**, `unwrap` interdit hors des tests. Rien d'une entrée étrangère ne peut faire paniquer le programme.
- **Toute entrée est bornée** : taille, profondeur, durée, nombre de requêtes.
- **La politique est la seule porte.** `PublicRecord` ne se construit que par `Policy::apply`. `PublicRecord::from_store` n'est appelé que par `silene-store`.
- **Un lien suit la fiche qu'il désigne.** Son nom est toujours le titre publié de cette fiche, jamais celui que la source lui donne, qui est souvent le titre d'une fiche cachée. Tant qu'elle n'est pas publiée, rien du lien ne sort : le magasin garde seulement son genre et l'identifiant visé (table `held`). La fiche qui le porte change dès que l'autre paraît, disparaît ou change de titre. Un nom donné sans identifiant est un simple texte, et reste. Un ensemble (collection, album, fonds) n'est pas une fiche : un connecteur ne le nomme que si la source le dit public, et par un titre qu'elle montre, jamais par celui qu'elle joint au lien.
- **Jamais un silence** : ce qu'un lecteur ne reprend pas va dans `SourceRecord::unread`, ce qu'il juge sensible dans `withhold`, sans la valeur.
- **Une valeur ne dit jamais plus que sa source** : pas d'auteur tiré d'une attribution qualifiée, pas de date devinée, pas d'identifiant inventé.
- **Données d'essai** : vraies, de source et de licence nommées dans un `README` à côté d'elles et dans `NOTICE`. Sinon construites, et dites comme telles.
- **Tests** : `cargo test --workspace` marche hors ligne, sur les trois systèmes, en moins de deux minutes. Ce qui demande un vrai logiciel ou le réseau est `#[ignore]` et lancé par sa propre tâche de CI.
- **Avant de livrer** : `cargo fmt`, `cargo clippy --workspace --all-targets` sans avertissement, `cargo test --workspace`. Si `crates/silene` a changé, aussi `cargo clippy -p silene --target x86_64-pc-windows-gnu --all-targets` : le code propre à Windows ne se compile pas autrement sous Linux.

## Une bibliothèque de plus

Quand `Cargo.lock` change, `cargo deny check` dit si la licence et l'origine conviennent, et `packaging/licences/licences.sh` réécrit `crates/silene/licences.txt`, que le programme montre et que chaque paquet emporte. Le workflow *Dependencies* refuse une liste périmée.
