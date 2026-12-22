# Les pages publiques, dans un vrai navigateur

Le catalogue fabriqué des tests (`crates/silene-server/examples/demo.rs`) est
servi, puis chaque sorte de page est ouverte dans Chromium : ordinateur,
ordinateur en sombre, téléphone de 360 pixels.

    cargo build -p silene-server --example demo
    npm ci && npx playwright install chromium
    node run.js

Sur chaque page : aucun défaut selon axe-core (WCAG 2.2 A et AA, bonnes
pratiques), aucun débordement en largeur, aucune erreur dans la console, rien
qui vienne d'un autre site que les images des notices. Une recherche est aussi
faite au clavier seul, sans script. Les captures vont dans `out/`.

`SILENE_DEMO` désigne un autre programme que `target/debug/examples/demo`.
