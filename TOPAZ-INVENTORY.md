# Inventaire Topaz

## Démarrage autonome NOX

Depuis le dossier nox, sans carte SD ni flash, lancer séparément du test Adreno.

```bash
./tools/build_inventory.sh
fastboot boot build-output/nox-boot-topaz-inventory-v2.img
```

Photographier depuis « Topaz inventory V2 » jusqu’à la dernière ligne visible.
La sonde s’arrête volontairement avant les autres pilotes. Un accès matériel
même en lecture peut bloquer le démarrage. Dans ce cas, relever le dernier
repère et redémarrer manuellement. La v1 a atteint la fin sur Topaz avec des objets GLINK de 32 et 16 384 octets
pour le modem et l’ADSP, sans FIFO RX détectée. TSENS indiquait NotReady.
La v2 affiche TRDY à titre indicatif et vérifie le bit VALID de chaque canal
jusqu’à trois fois par mesure comme dans tsens_read_temp sous Linux.
Elle exclut les données sans VALID même si le code brut se répète.

La carte mémoire suit le fichier Linux sm6225.dtsi. La sonde lit la table
SMEM à 0x461ff000, puis les en-têtes des partitions privées APPS associées
aux hôtes 1 (modem), 2 (ADSP) et 5 (CDSP). Elle affiche les tailles des
objets GLINK non cachés 478, 479 et 480. Une taille nulle indique que
l’entrée n’a pas été trouvée. Une partition peut être vide avant le lancement
du firmware. Sa présence ne prouve aucune connexion. La sonde ne prend
aucun verrou interprocesseur, vérifie les bornes des entrées et relit les
limites après parcours. Ce relevé reste indicatif si un autre processeur
modifie la mémoire pendant la lecture. Aucun contenu de FIFO n’est affiché.

TSENS utilise SROT à 0x04410000 et TM à 0x04411000. La sonde laisse les
réglages du bootloader intacts. Si le contrôleur v2 est actif et en mode
température, elle tente 20 mesures espacées de 100 ms sur les canaux activés.
Les valeurs min et max sont en dixièmes de degré Celsius. N compte les
mesures valides entre −40 et 150 °C. Une zone indisponible peut simplement
être désactivée. Les noms des zones suivent le DTS et désignent des points
de mesure sur le SoC, sans indiquer si le modem ou le Wi-Fi fonctionne.

## Référence Linux sur le téléphone

Sur le PC, exécuter `./tools/build_qrtr.sh`. Sous Linux ARM64 sur Topaz,
placer `build-output/nox-qrtr-linux-arm64` et `tools/linux_topaz_report.sh`
dans un même dossier, puis exécuter `sh linux_topaz_report.sh`. Le script
peut aussi lire sysfs sans le binaire. Les températures Linux sont en
millièmes de degré. La commande ne demande aucun identifiant d’abonné.

Le binaire effectue une recherche locale QRTR, limitée à 1 024 datagrammes
et trois secondes cumulées d’attente. Seules les notifications du port de
contrôle local sont retenues. « End of lookup » marque la fin de la liste.
WLFW concerne le firmware Wi-Fi, NAS le réseau, WMS la messagerie et VOICE
la voix. Une annonce ne garantit ni accès à la SIM ni inscription réseau.
Le binaire n’envoie aucune requête QMI aux services.

## Analyse hors ligne

```bash
python3 -I tools/ssc_registry.py
rustc --edition=2024 tools/qmi_decode.rs -o build-output/qmi-decode
echo 1A:06:08:00:10:0F:18:03 | build-output/qmi-decode proximity
echo 02:01:00:07:00:07:00:02:04:00:00:00:00:00 | build-output/qmi-decode qmi
```

Le premier outil lit les configurations de l’archive hexagonrpcd locale.
Le registre inclut trois candidats gyro (BMI3X0, ICM4X6XX et LSM6DSO).
Les deux premiers ont la même adresse et des orientations différentes.
La sélection exige une identification par le DSP. Le programme ne sonde
aucun bus et ne modifie aucun fichier de calibration.

Le décodeur accepte une trame hexadécimale par ligne. Le mode qmi attend
l’en-tête de sept octets et les TLV, sans enveloppe QRTR ni QMUX. Il imprime
les types et tailles, et le résultat standard s’il existe. Le mode proximity
attend le champ SSC délimité commençant par 1A décrit dans
`../tapas-mainline-project/docs/proximity.md`. Il conserve le drapeau near
du DSP. La valeur brute 15 apparaît dans les deux séries de mesures.

Les modules QRTR et QMI sont testés hors ligne. Leur branchement au noyau
NOX dépend encore du démarrage des processeurs distants et du transport
GLINK. La sonde NOX ne lance aucun firmware, appel, SMS ou accès réseau.

## Résultat physique v2

Sur Topaz, les 16 canaux ont fourni 20 mesures valides chacun avec TRDY à
zéro. Les extrêmes observés sont 30,6 et 33,3 °C. Le canal GPU va de 31,4
à 32,1 °C. Le profil Adreno v15 réutilise cette lecture en début et en fin
de test, sans relancer la sonde SMEM ni attendre deux secondes.

## V44 — premières couches des pilotes

Dans Paramètres → Réseaux → Diagnostic GLINK, NOX lit les tailles des
descripteurs et FIFO du modem, de l’ADSP et du CDSP. Les tailles ne
prouvent pas que les services répondent. Zéro signifie qu’aucune entrée
correspondante n’a été trouvée dans la partition lue. Une partition
absente ou incohérente donne « Indisponible ». Aucune écriture SMEM.

Les modules Rust suivants sont testés sur ordinateur. Le raccordement
physique reste à faire.

- Wi-Fi et modem. `topaz_clients.rs` prépare les requêtes WLFW Capabilities
  et NAS Get Serving System. Les deux portent le numéro 0x24. La réponse
  doit correspondre au nœud, au port, à la transaction et au service
  choisi lors de la découverte. NOX doit encore démarrer les processeurs
  distants et raccorder GLINK à QRTR.
- Bluetooth WCN3950. Commande H4 Read Local Version et décodage de
  Command Complete. Alimentation, UART et chargement du firmware manquent.
- Gyroscope. Décodage du sous-ensemble SSC à trois valeurs compactées
  dans le champ 1 et précision dans le champ 2. Les vitesses sont en
  radians par seconde multipliés par 65536 dans le repère du DSP.
  Il reste à découvrir le capteur et à obtenir son flux.
- Caméra et lampe. `topaz_camera.rs` vérifie les identifiants S5KJN1,
  S5K3L6 et OV08D10 sur les deux bus CCI. La séquence KTD2691 demande
  environ 30 mA en mode torche pendant 100 ms et vérifie le retour au
  repos. Elle n’est exécutée que sur bus simulé. Une erreur de coupure
  nécessite une coupure indépendante avant tout nouvel essai. Les rails,
  horloges, contrôleurs CCI et la capture CSI restent à intégrer.
- Audio. Le lecteur prépare des échantillons stéréo. La route physique
  du DTS Linux passe par Q6APM, RX_CODEC_DMA_RX_0, le WCD9370 sur SoundWire
  et l’ampli AW87xxx à l’adresse 0x59. Aucun de ces étages n’est activé.

### Essais sous Linux

`bash tools/build_qrtr.sh` produit deux exécutables ARM64. L’inventaire
historique reste passif après sa découverte locale. Le nouveau binaire
`build-output/nox-radio-linux-arm64` doit être lancé séparément sous Linux
sur le téléphone. Il interroge chaque service découvert au plus une fois,
sans recherche de réseau, connexion, SMS ni appel. Vérifier les lignes
NAS et WLFW même si l’inventaire termine avec succès.

```bash
rustc --edition=2024 tools/qmi_decode.rs -o build-output/qmi-decode
echo 040e0c01011000090301091d000500 | build-output/qmi-decode hci
echo 0a0c0000803f000000bf000000001003 | build-output/qmi-decode gyro
```

Ces deux trames sont des exemples synthétiques. Les références matérielles
sont les fichiers locaux Linux `sm6225-xiaomi-{common,camera}.dtsi`,
`leds-ktd2691.c`, les pilotes V4L2 des trois capteurs et
`ath10k/qmi_wlfw_v01.c`.

## V45 — diagnostic audio et test de la sortie Linux

Le relevé V44 donne 32 / 16384 / 0 pour le modem et l’ADSP, 0 / 0 / 0
pour le CDSP. Le DSP distant fournit la FIFO 480. Sans elle, aucun
canal de retour GLINK n’est disponible pour les commandes AudioReach.

Musique → Diagnostic audio lit la réservation DTB statique no-map
0x53800000–0x55afffff, interroge PAS_IS_SUPPORTED pour le périphérique 1
si disponible et relève les quatre indices du descripteur SMEM 478
(TX tail/head, RX tail/head). RAM et PAS indiquent des prérequis.
Ils ne garantissent ni le démarrage du DSP ni une route audio active.
Un indice zéro peut aussi désigner une FIFO vide.

Lancer `bash tools/test_audio.sh` dans NOX. Le test du firmware reconstruit
les segments de l’ADSP local dans un tampon hôte de 35 Mio. Les fichiers
sont contrôlés avant la copie. Le test ne remplace pas l’authentification
TrustZone. Le bureau ne modifie pas la mémoire réservée de l’ADSP.
Il reste à coordonner les votes RPM LPI_CX et LPI_MX, XO, PAS, SMP2P,
GLINK adsp_apps et le graphe Q6APM puis SoundWire et l’ampli.

Pour tester séparément la sortie sous Linux sur le Redmi, utiliser les deux
fichiers locaux `build-output/nox-music-linux-arm64` et
`build-output/speaker_linux.py` dans le même répertoire. Le premier
contient le morceau privé. Sous Linux, sélectionner le profil HiFi et le
haut-parleur, puis lancer `python3 speaker_linux.py` avec pactl et paplay
disponibles. Le script refuse une sortie ambiguë. Le test QEMU compare
le flux entier du binaire ARM64 au rendu hôte, sans ouvrir de sortie audio.

### V46 — Diagnostic du DSP audio

Dans Musique → Diagnostic audio, relever les lignes ADSP, TX/RX et SMP2P.
Des index GLINK tous à zéro ne permettent pas de conclure sur le démarrage.
IN lit les bits de slave-kernel dans SMEM 443 du PID 2, ou affiche ? si
la lecture est impossible. Les bits 0 à 3 indiquent respectivement erreur
fatale, prêt, transfert de contrôle et confirmation d’arrêt. Ce sont des
niveaux instantanés. OUT indique seulement la présence d’une allocation
de taille compatible pour SMEM 429. Le diagnostic reste en lecture seule.

Sur PC, tools/test_audio.sh simule les demandes LPI_CX, LPI_MX et XO
après celles du GPU sur le même canal RPM. Le test vérifie l’arrêt si
une confirmation manque. La V46 ne lance pas cette séquence sur le Redmi.

### V47 — Comparaison PAS et délai du réveil

Sur le Topaz en V46, RAM OK, PAS 1 NON, index TX et RX à zéro,
SMP2P IN ? et OUT NON. Le pilote Linux qcom_q6v5_pas utilise bien
l’identifiant 1 pour sm6115-adsp-pas sans conditionner le démarrage
à cette requête de support. La V47 interroge aussi le GPU (13) comme
témoin après le démarrage ZAP réussi. Aucune commande de démarrage
du DSP audio n’est envoyée par ce diagnostic.

Dans Écran et code, les trois valeurs mesurent les millisecondes depuis
le retour de la commande d’extinction jusqu’à la première lecture tactile
réussie, au premier contact détecté et à la décision de réveil. Elles
incluent le temps de réaction humain pour les deux dernières et excluent
le délai physique de rallumage de la dalle.

### V48 — Firmware ADSP embarqué et préparation de SMP2P

En V47, PAS_IS_SUPPORTED renvoie NON pour 1 et 13 malgré ZAP fonctionnel.
Le bureau affiche désormais RAM, MDT et le nombre d’octets entre les
frontières libre et cache de la partition privée SMEM de l’ADSP. Zéro
peut aussi signaler une partition illisible. Cette mesure ne réserve rien.

Le build desktop assemble adsp.mdt et les segments de taille non nulle
du dossier Linux TAPAS. Il vérifie le SHA-256 avant compilation. MDT OK
indique la validation du découpage et des adresses en Rust. Le firmware
reste dans l’image du noyau. Aucun transfert physique vers le DSP, appel
d’authentification ADSP ou démarrage distant ne fait partie de ce test.

Le test hôte reconstruit les 35 Mio à partir des deux formats et compare
tous les octets. Il simule aussi une nouvelle entrée privée 429 (360 octets)
et les transitions READY et fatal. Avant publication réelle il faudra
prendre le verrou matériel SMEM, revérifier les deux frontières et
l’absence de doublon, publier avec barrières et signaler APCS 10.
La voie de lecture Linux est RX_CODEC_DMA_RX_0, RX macro, SoundWire,
WCD9370 AUX et AW87XXX (voir sm6225-xiaomi-common.dtsi).

### V49 — Publication SMP2P sur demande

Musique → Diagnostic audio reste une lecture. Toucher ensuite
« Initialiser SMP2P » demande la publication de master-kernel (429).
Le pilote prend le verrou TCSR 3 et accepte uniquement la disposition
froide du Topaz observée en V48, avec les deux entrées GLINK, 180128
octets disponibles et aucune entrée 429. Il prépare puis relit 360 octets
avant d’avancer la frontière libre. Il relâche le verrou avant le signal
APCS 10. Les entrées préexistantes ne sont pas remplacées.

Résultat attendu après publication seule, OUT OUI et 179768 octets libres.
IN peut rester inconnu car le DSP n’est pas démarré par cette opération.
Un échec après publication ne provoque aucun retour arrière sur un
emplacement déjà visible. Le test modifie la RAM partagée, sans écriture
sur le stockage. Les tests hôte couvrent aussi verrou occupé, absence de
place, mauvais PID, corruption à la relecture et double publication.

### V50 — Incident sur Topaz, ne pas relancer ce test

V49 sur Topaz confirme OUT OUI et 179768 octets libres après publication.
Sur V50, le téléphone a redémarré au toucher de « Tester alim. DSP ».
Fastboot ne fournit pas la cause du redémarrage. Le dernier message
transmis ou confirmé reste inconnu. Les messages 8–10 et 11–13 visaient
respectivement LPI_CX et LPI_MX, 14–15 XO et 16–21 le retrait des votes
LPI. La simulation des réponses RPM ne valide pas les effets matériels
de ces demandes. La V50 ne lançait pas le firmware ADSP.

### V51 — Contrôle RPM sans émission

Musique → Diagnostic audio → Initialiser SMP2P → Vérifier RPM sans envoi.
La première action de publication reste celle de V49 et écrit l’entrée
SMEM puis signale APCS 10. Le contrôle RPM suivant dispose uniquement
d’une fonction de lecture du canal déjà ouvert au démarrage pour le GPU.
Il vérifie les index avant et après préparation locale des 14 trames
(784 octets). Aucun message audio n’est placé dans la FIFO RPM et
aucune réponse matérielle n’est attendue. Le code de transmission V50
est limité aux tests hôte. Une réussite ne permet pas de déduire quelle
étape de la V50 a causé le redémarrage.

### V52 — Redémarrage après incident

Après un gel d’environ deux secondes en V50, le premier essai V51
s’arrête avant la configuration CP. Sur la photo 1000041600 la valeur
G0 semble être 0x022e60ff. Cette valeur seule reproduit Context sur
l’ancien modèle hôte. Elle conserve TYPE=FAULT et CBNDX=255 avec
PRIVCFG=UNPRIV. V52 accepte cette variante exacte uniquement pour
la soumission avec SMR nul et les contrôles CB0 habituels. La cible
programmée reste 0x002c6000 et sa relecture précède le routage.
Une interruption ou un pointeur shadow inattendu est signalé séparément.

Après passage par Linux la V51 a atteint le bureau et affiché 784 octets
sans émission. Cela ne détermine pas la cause du redémarrage V50.
Le rapport Linux facultatif tools/linux_topaz_report.sh relève les états
LPI et les horloges XO et LPASS si debugfs est déjà accessible. Ce relevé
décrit un instant et ne restitue pas la séquence de démarrage.

### V53 — Vérification hors ligne et relecture RPM

V52 a atteint le bureau sur le Redmi. Dans V53 le même contrôle RPM
relit aussi les sept requêtes GPU et leurs réponses dans les anciennes
cases des FIFO. GPU TX et ACK comptent les trames encore conformes aux
messages 1 à 7. Les cases consommées peuvent être réutilisées. Un
compte partiel ne remet pas en cause les confirmations reçues au boot.
Les 784 octets calculés restent en RAM locale. Aucun vote audio émis.

Le script `bash tools/test_audio.sh` teste aussi la requête GET_SPF_STATE
et les réponses GPR du service AudioReach dans topaz_apm.rs. Ce code
suppose un canal adsp_apps ouvert, teste les identifiants d’intent et
le token et ne communique pas encore avec l’ADSP physique.

Le noyau Linux de référence a CONFIG_QCOM_SMD_RPM=y et ni kprobes ni
ftrace. `bash tools/linux_audio_trace.sh` compile une copie instrumentée
du pilote dans build-output/linux-audio, sans modifier les sources Linux
ni installer de module. Pour relever des événements réels il faudra
intégrer tools/topaz-audio-rpm.patch dans une construction Linux de test
et la démarrer. Les lignes NOX_RPM décrivent les votes scalaires LPI et
XO, leur identifiant Linux et leur code retour. Ces ressources peuvent
être partagées. Le journal ne prouve pas à lui seul quel pilote a voté.
Sur l’hôte, `build-output/audio-trace < journal-linux.txt` associe chaque
vote identique aux numéros de messages V50, sans les rejouer.

### V54 — Horloge XO seule

Résultat V53 sur Topaz ⋅ GPU TX 7/7 ACK 7/7 RAM 784 o. Ces sept
réponses concernent le GPU. La cause du redémarrage V50 reste inconnue.

Correction des hypothèses V48–V53. Le DTB sm6225-xiaomi-topaz.dtb déclare
deux domaines LPI sur remoteproc@a400000. Dans le Linux local,
drivers/remoteproc/qcom_q6v5_pas.c associe qcom,sm6115-adsp-pas à
adsp_resource_init, sans proxy_pd_names. qcom_pas_pds_attach renvoie
donc zéro. Ce pilote PAS ne demande directement aucun vote de domaine
pour cet ADSP. Les autres consommateurs Linux peuvent en faire.

Le script python3 tools/linux_xo_check.py vérifie ce chemin dans les
sources voisines et le DTB de staging. Il exécute clk_smd_rpm_prepare
sur PC avec un pair actif seul et un RPM simulé. Le résultat suppose
un premier utilisateur de XO. Aucun journal matériel Linux enregistré.

Après publication SMP2P et vérification RPM, une pression distincte
après 1,2 s sur Activer XO seul utilise la session GPU une seule fois.
Les 112 octets correspondent aux messages 8 et 9, clk0[0] Enab=1
actif puis sommeil. Un ACK exact est exigé avant de continuer. Aucun
retrait de vote pendant cette session. Un échec arrête la séquence
sans nouvel essai. L'ancien plan V50 est exclu de la cible bare metal.
Aucun lancement PAS ni écriture de mémoire firmware. XO ACK 2/2 indique
l'acceptation des demandes par RPM. L'état physique de l'horloge,
le démarrage ADSP et la sortie audio restent à vérifier.

### V55 — Chargement puis démarrage ADSP à la demande

V54 sur Topaz ⋅ XO ACK 2/2, DSP non lancé. V55 conserve ces deux
demandes. Aucune opération PAS audio au démarrage du bureau.

Dans Musique, après SMP2P, la vérification RPM et XO, attendre deux
secondes entre les boutons. Charger DSP appelle INIT_IMAGE (#1) avec
les 9580 octets MDT en RAM alignée et réservée, puis MEM_SETUP (#2)
pour la région no-map de 35 Mio à 0x53800000. La copie des 35 segments
ne commence qu'après les deux succès. Les octets de fin de chaque
segment sont mis à zéro, les intervalles non décrits restent intacts.

Démarrer DSP demande AUTH_AND_RESET (#5) une seule fois. La réservation
DTB et la disposition SMEM initiale sont revérifiées avant chaque étape.
L'absence de FIFO distante et d'entrée SMP2P entrante constitue un indice
de démarrage à froid, sans garantie électrique sur l'état du DSP.
Un blocage ou un redémarrage reste possible. Aucun arrêt PAS ni reprise
sur erreur dans ce prototype. Utiliser uniquement en boot temporaire.

Actualiser relit manuellement l'entrée slave-kernel de SMEM 443 et les
pointeurs GLINK. Le bit 0 signale fatal, le bit 1 READY et le bit 2
handover. Le diagnostic peut manquer un signal transitoire. Il n'ouvre
aucun canal audio et ne configure ni le codec ni l'ampli.
