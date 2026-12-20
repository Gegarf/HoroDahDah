## HoroDahDah — Suivi partagé

Application de bureau Windows en Rust conçue pour les cabinets d’architectes d’intérieur. Elle permet de suivre le temps passé et d’évaluer la rentabilité des projets de l’année en cours à partir d’un fichier JSON partagé. Chaque poste exécute l’application localement.

## Démarrage et configuration

    Fenêtre Options : ne s’ouvre pas au démarrage. Cliquez sur Options pour renseigner le chemin SMB commun vers le fichier partagé (ex. \\NAS\Projets\projets.json), régler l’intervalle d’actualisation (5 secondes par défaut), puis cliquer sur Enregistrer.

    Migration : si les options pointent encore vers un fichier projets.xml, l’application le convertit au démarrage vers un fichier projets.json voisin et actualise le chemin enregistré. Le XML source est conservé. Un ancien chemin XML saisi dans Options est également converti ; les nouvelles données sont ensuite enregistrées en JSON.

    Sauvegarde des options : les préférences sont enregistrées dans le profil Windows de l’utilisateur, quel que soit le dossier de lancement. Un éventuel ancien options.json présent dans le dossier de lancement est repris automatiquement.

## Gestion des projets et des missions

    Ajouter un projet : saisissez le nom et la valeur du projet, puis cliquez sur + Ajouter ou appuyez sur Entrée depuis l’un des champs.

    Affichage et tri : les projets de l’année en cours sont triés par ordre alphabétique (Ascendant A → Z ou Descendant Z → A), un choix mémorisé sur chaque poste. Les noms longs tiennent sur une seule ligne, le taux horaire s’affiche à droite des heures travaillées, les valeurs d’heures et de taux sont centrées sous leurs en-têtes, et l’alerte de taux apparaît à côté du montant afin de conserver des cartes de hauteur uniforme.

    Missions : cliquez sur le nom d’un projet pour déplier ou replier ses étapes (Esquisse, Avant-Projet, Projet, Chantier). N’ajoutez que les missions utiles :

        Dès qu’un projet comporte des missions, ses boutons d’heures globaux sont remplacés par les compteurs de chaque mission (+ 1 h / − 1 h sur une même ligne dans un panneau compact). Les projets sans mission gardent leur compteur classique.

        Les heures et montants affichés sur la carte du projet agrègent ceux de ses missions.

        Chaque mission affiche son montant en euros sans libellé superflu, ses heures et son taux horaire sans intitulé répété.

    Modifier et supprimer :

        Modifier (à gauche de Supprimer) permet de mettre à jour le nom et la valeur d’un projet.

        Supprimer (légèrement teinté en rouge) demande confirmation avant de supprimer un projet ; retirer une mission requiert également une confirmation.

## Apparence

    Thème : basculez entre Mode sombre et Mode clair via le bouton en haut de la fenêtre. Le choix est mémorisé localement, accompagné d’une icône d’horloge assortie au thème et de coins arrondis sur les fenêtres, cartes et boutons.

    Police : utilise Calibri si installée sur Windows, sinon la police intégrée de secours.