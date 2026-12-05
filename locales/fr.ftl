# rosier: fr strings (Project Fluent). See locales/en.ftl for the reference.

app-title = Rosier
app-generic = Visionneuse de photos et vidéos
app-description = Visionneuse rapide pour de très grands dossiers de photos et vidéos. Jusqu’à quatre à la fois.

onboard-folders-title = Où sont vos photos et vidéos ?
onboard-folders-body = Les sous-dossiers sont inclus. Vous pourrez en ajouter plus tard.
onboard-folders-add = Ajouter un dossier…
onboard-folders-none = Déposez des dossiers ici, ou ajoutez-les ci-dessous
onboard-folders-remove = Retirer
onboard-folders-register = Ajouter rosier au menu des applications
onboard-folders-next = Ouvrir

side-library = Bibliothèque
side-all = Tous les médias
side-favorites = Favoris
side-rated = 3 étoiles et plus
side-continue = Reprendre
side-sources = Dossiers
side-hidden = Dossiers masqués
side-show = Afficher à nouveau
side-add = Ajouter un dossier…

tool-sort-name = Nom
tool-sort-taken = Prise
tool-sort-date = Modifié
tool-sort-size = Taille
tool-view-grid = Parcourir

grid-items = { $count ->
    [one] { $n } élément
   *[other] { $n } éléments
}
grid-empty = Aucun résultat.
grid-loading = Ouverture de la bibliothèque…
grid-unreadable = Illisible
grid-pick-banner = Cliquez sur un fichier pour lire son dossier dans le volet { $n }
grid-pip-banner = Cliquez sur un fichier pour le lire dans le volet incrusté
grid-pick-cancel = Annuler

pane-empty-title = Le volet { $n } est vide
pane-empty-pick = Choisir dans la bibliothèque
pane-loading = Chargement…
pane-error = Impossible de lire ce fichier
pane-secs = { $n } s

status-thumbs = Création des miniatures ({ $n })
status-rescan = Nouvelle analyse : { $added } nouveaux, { $gone } disparus
status-index-error = Impossible de lire la bibliothèque : { $error }
status-rescan-error = Impossible de réanalyser : { $error }

help-title = Raccourcis clavier
help-browse = Bibliothèque
help-player = Lecteur
help-video = Vidéo
help-move = Déplacer la sélection
help-page = Page précédente ou suivante
help-open = Ouvrir
help-fav = Favori
help-rate = Étoiles ; Ctrl+0 les retire
help-tiles = Taille des miniatures
help-sidebar = Afficher ou masquer la barre latérale
help-split = 1, 2 ou 4 volets
help-play = Lecture, pause, diaporama
help-prevnext = Précédent ou suivant
help-zoom = Zoom
help-book = Vue livre : une ou deux pages
help-zoomreset = Ajuster au volet ou taille réelle
help-lockview = Garder le zoom pour l'image suivante
help-info = Infos du fichier (Exif)
help-seek = Reculer ou avancer de 10 s
help-frame = Une image en arrière ou en avant
help-speed = Vidéo plus lente ou plus rapide ; Retour arrière : vitesse normale
help-chapter = Chapitre précédent, suivant
help-subs = Sous-titres
help-audio = Piste audio
help-volume = Volume
help-wheelbar = Sur la barre ou le volume : ±5 s, ±5
help-mute = Couper ou rétablir le son de ce panneau
help-interval = Intervalle du diaporama
help-nextpane = Volet suivant
help-syncview = Zoomer et déplacer tous les panneaux ensemble
help-shuffle = Aléatoire
help-pip = Image dans l'image
help-full = Plein écran
help-back = Retour à la bibliothèque
help-close = Appuyez sur ? ou Échap pour fermer
tracks-audio = Audio
tracks-subs = Sous-titres
tracks-off = Désactivés
tracks-n = Piste { $n }
tracks-unknown = Langue inconnue
sponsor-title = Soutenir rosier
sponsor-body = rosier est gratuit et open source. S'il vous est utile, vous pouvez soutenir son développement sur GitHub Sponsors.
sponsor-open = Ouvrir GitHub Sponsors
sponsor-close = Fermer

key-wheel = Molette
key-ctrl = Ctrl
key-space = Espace
key-enter = Entrée
key-esc = Échap
key-pgup = Pg préc
key-pgdn = Pg suiv
info-camera = Appareil
info-lens = Objectif
info-exposure = Exposition
info-taken = Prise le
tip-prev = Précédent
tip-next = Suivant
tip-slideshow = Diaporama
tip-fade = Fondu entre les images du diaporama
tip-tracks = Sous-titres et pistes audio
tip-split1 = Un panneau
tip-split2stacked = Deux panneaux, empilés
tip-split2side = Deux panneaux, côte à côte
tip-split4 = Quatre panneaux
tip-photos = Photos seulement
tip-videos = Vidéos seulement
tip-language = Langue
fit-contain = Ajuster
fit-cover = Remplir
fit-stretch = Étirer
fit-actual = Taille réelle
tip-fit = Comment l'image remplit le panneau
tip-book = Vue livre
motion-live = LIVE
book-off = Un à la fois
book-single = Une page
book-spread = Double page
book-comic = BD (couverture seule)
book-vertical = Défilement vertical
book-rtl = De droite à gauche
book-ltr = De gauche à droite
about-license = Publié sous licence MIT.
about-third-party = Licences tierces
about-source = Code source
