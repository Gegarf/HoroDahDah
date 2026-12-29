<div align="center">

# HoroDahDah

**Suivi du temps et de la rentabilité pour les cabinets d’architecture d’intérieur**

[![Dernière version publiée][badge-version]](https://github.com/Gegarf/HoroDahDah/releases/latest)
[![État de l’intégration continue sur main][badge-ci]](https://github.com/Gegarf/HoroDahDah/actions/workflows/rust.yaml?query=branch%3Amain)
![Plateforme Windows 64 bits][badge-windows]
![Langage Rust][badge-rust]

[Installation](#installation) · [Utilisation et maintenance](#utilisation-et-maintenance) · [Développement](#développement)

</div>

---

- 🗂️ **Partager** les projets entre plusieurs postes grâce à un fichier JSON sur le NAS.
- ⏱️ **Suivre** les heures par projet ou par mission, de l’esquisse au chantier.
- 📊 **Évaluer** la rentabilité avec le taux horaire de chaque projet et la moyenne du portefeuille.

## Installation

Téléchargez [HoroDahDah.exe](https://github.com/Gegarf/HoroDahDah/releases/latest/download/HoroDahDah.exe) et lancez-le depuis un dossier où votre compte Windows peut écrire.

Dans **Options**, renseignez le même chemin SMB sur tous les postes, par exemple `\\NAS\Projets\projets.json`. Le fichier existant est ouvert lorsque vous quittez le champ. Pour initialiser un nouveau partage, utilisez **Créer un nouveau fichier à ce chemin**.

## Utilisation et maintenance

- **Projets** · Saisissez un nom et une valeur, puis cliquez sur **Ajouter**. Cliquez sur un projet pour afficher ses missions. Les boutons d’heures agissent à l’échelle du projet ou de ses missions, selon sa configuration.
- **Taux horaire** · Le taux tient compte des montants des projets ou missions qui ont des heures saisies. La valeur totale affichée comprend aussi les montants sans heures.
- **Partage** · L’actualisation automatique se fait toutes les secondes. Si un fichier partagé disparaît, vérifiez l’accès au NAS ou restaurez le fichier avant de reprendre la saisie.
- **Migration XML** · L’ouverture d’un ancien fichier XML crée un JSON voisin et conserve le XML source. Si le JSON existe déjà, l’application l’ouvre directement.
- **Options locales** · Le thème, le tri, la fréquence d’actualisation et l’état maximisé sont enregistrés dans `%APPDATA%\SuiviStudio\options.json`. Une version illisible remplacée est conservée à côté, dans un fichier `options.json.*.bak`.
- **Mises à jour** · Ouvrez **À propos** pour installer une version disponible. L’application compare l’empreinte SHA‑256 de l’exécutable téléchargé à celle publiée par GitHub avant l’installation.

## Développement

Sur Windows, avec Rust et les outils de compilation Visual Studio installés, lancez ces commandes depuis le dépôt.

```powershell
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --release
```

La CI publie l’exécutable Windows lorsque le tag de la release correspond à la version de `Cargo.toml`, par exemple `v2.4.0`, et que les vérifications passent.

[Versions publiées](https://github.com/Gegarf/HoroDahDah/releases)

[badge-version]: https://img.shields.io/github/v/release/Gegarf/HoroDahDah?style=flat&color=e4cfb7&label=version&labelColor=f4ebe1
[badge-ci]: https://img.shields.io/github/actions/workflow/status/Gegarf/HoroDahDah/rust.yaml?branch=main&style=flat&label=CI&labelColor=f4ebe1
[badge-windows]: https://img.shields.io/badge/Windows-x64-e4cfb7?style=flat&labelColor=f4ebe1
[badge-rust]: https://img.shields.io/badge/Langage-Rust-e4cfb7?style=flat&logo=rust&labelColor=f4ebe1
