# HoroDahDah — suivi partagé

Application de bureau Windows écrite en Rust. Chaque utilisateur lance l’application sur son ordinateur ; le Synology héberge le fichier XML partagé. Les projets sont affichés par ordre alphabétique; choisissez **Ascendant (A à Z)** ou **Descendant (Z à A)** dans la fenêtre **Options**. Ce choix est mémorisé sur cet ordinateur. Dans chaque ligne de projet, le taux horaire apparaît à droite des heures travaillées. Les noms de projet longs sont tronqués sur une seule ligne et l’alerte de taux est affichée à côté du montant : les cartes gardent ainsi une hauteur uniforme.

## Apparence

Utilisez le bouton **Mode sombre / Mode clair** en haut de la fenêtre pour changer le thème ; votre choix est mémorisé sur cet ordinateur. L’application utilise Calibri si elle est installée dans Windows, sinon la police intégrée de secours. Les boutons, cartes et fenêtres ont des coins arrondis et une icône originale d’horloge assortie au thème.

## Démarrage

La fenêtre **Options** ne s’ouvre pas automatiquement. Cliquez dessus pour choisir le même chemin SMB vers `projets.xml` sur chaque poste, par exemple `\\NAS\Projets\projets.xml`, puis définissez le délai d’actualisation (30 secondes par défaut) et cliquez sur **Enregistrer**. Les options sont conservées dans le profil Windows de l’utilisateur, indépendamment du dossier depuis lequel le programme est lancé. Les anciens `options.json` dans le dossier de lancement sont repris automatiquement s’ils existent.

Pour ajouter un projet, saisissez son nom et sa valeur puis cliquez sur **+ Ajouter** ou appuyez sur **Entrée** depuis l’un des champs. Cliquez sur le nom d’un projet pour développer ou réduire ses Missions : **Esquisse**, **Avant-Projet**, **Projet** et **Chantier**. Ajoutez uniquement les étapes utiles. Chaque mission affiche son prix en euros sans libellé superflu, ses heures, son taux horaire (sans intitulé répété) et ses commandes **+ 1 h / − 1 h** sur une ligne horizontale dans un panneau compact. Dans la liste des projets, les valeurs des heures et du taux horaire sont centrées sous leurs intitulés. Dès qu’un projet possède des Missions, ses boutons d’heures sont remplacés par les compteurs individuels; les projets sans mission conservent leur compteur habituel. Les heures et valeurs affichées sur le projet regroupent celles de ses Missions. Le bouton **Modifier**, à gauche de **Supprimer**, permet de changer le nom et la valeur d’un projet. **Supprimer** est teinté légèrement en rouge et demande une confirmation avant d’effacer le projet; le retrait d’une mission demande également une confirmation.

## Synology

Dans DSM, activez SMB et créez un dossier partagé en lecture et écriture pour les utilisateurs. Le partage doit autoriser la création et la modification de `projets.xml`. Les changements sont enregistrés lors des actions ; les autres postes les chargent selon leur intervalle ou avec le bouton **Actualiser**. Pour un nouvel XML, l’application y initialise les projets présents ; un XML existant est chargé sans être remplacé. Les accès simultanés ne sont pas verrouillés ; évitez de modifier le même projet depuis plusieurs postes au même moment.

Compilez avec `cargo build --release` dans un environnement Rust Windows. L’exécutable final optimisé est disponible sous `HoroDahDah.exe` dans le dossier du projet; la copie Cargo d’origine se trouve dans `target/release/horo_projets.exe`. Copiez `HoroDahDah.exe` sur chaque ordinateur Windows pour lancer l’application. Le NAS fournit le stockage partagé ; il n’exécute pas le programme.
