<div align="center">

# HoroDahDah

**Suivi du temps et de la rentabilité pour les cabinets d’architecture d’intérieur**

[![Dernière version publiée][badge-version]](https://github.com/Gegarf/HoroDahDah/releases/latest)
[![État de l’intégration continue sur main][badge-ci]](https://github.com/Gegarf/HoroDahDah/actions/workflows/rust.yaml?query=branch%3Amain)
![Plateforme Windows 64 bits][badge-windows]
![Langage Rust][badge-rust]

[Installation](#installation) · [Utilisation et maintenance](#utilisation-et-maintenance)

</div>

---

- 🗂️ **Gérer** les projets dans un fichier JSON local.
- ⏱️ **Suivre** les heures par projet ou par mission, de l’esquisse au chantier.
- 📊 **Évaluer** la rentabilité avec le taux horaire de chaque projet et la moyenne du portefeuille.

## Installation

Téléchargez [HoroDahDah.exe](https://github.com/Gegarf/HoroDahDah/releases/latest/download/HoroDahDah.exe) et placez-le dans un dossier où votre compte Windows peut écrire. Les données sont enregistrées dans `projets.json` à côté de l’exécutable, avec une sauvegarde `projets.json.bak` à chaque modification.

## Utilisation et maintenance

- **Projets** · Saisissez un nom et une valeur, puis cliquez sur **Ajouter**. Cliquez sur un projet pour afficher ses missions. Les boutons d’heures agissent à l’échelle du projet ou de ses missions, selon sa configuration.
- **Taux horaire** · Le taux tient compte des montants des projets ou missions qui ont des heures saisies. La valeur totale affichée comprend aussi les montants sans heures.
- **Fichier de données** · L’actualisation automatique se fait toutes les secondes. Au lancement, si `projets.json` et `projets.json.bak` sont tous les deux absents, un fichier `projets.json` vide est recréé automatiquement. Si `projets.json` disparaît en cours d’utilisation, restaurez-le à côté de l’exécutable avant de reprendre la saisie. Si le fichier est absent ou si son JSON est corrompu, le bouton **Restaurer projets.json.bak** permet de le recréer après confirmation.
- **Options locales** · Le thème, le tri, la fréquence d’actualisation et l’état maximisé sont enregistrés dans `%APPDATA%\SuiviStudio\options.json`. Une version illisible remplacée est conservée à côté, dans un fichier `options.json.*.bak`.
- **Mises à jour** · Pour un exécutable partagé en réseau, privilégiez le remplacement manuel. Pour une copie locale, **À propos** permet d’installer une version disponible après vérification de son empreinte SHA‑256.

[badge-version]: https://img.shields.io/github/v/release/Gegarf/HoroDahDah?style=flat&color=e4cfb7&label=version&labelColor=f4ebe1
[badge-ci]: https://img.shields.io/github/actions/workflow/status/Gegarf/HoroDahDah/rust.yaml?branch=main&style=flat&label=CI&labelColor=f4ebe1
[badge-windows]: https://img.shields.io/badge/Windows-x64-e4cfb7?style=flat&labelColor=f4ebe1
[badge-rust]: https://img.shields.io/badge/Langage-Rust-e4cfb7?style=flat&logo=rust&labelColor=f4ebe1
