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
