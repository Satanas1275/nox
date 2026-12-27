# Rootfs Nox sur microSD

L'objectif est de garder un petit kernel dans `boot.img` et de placer le
userspace sur une microSD. Cela évite de flasher le téléphone et de reconstruire
une image de démarrage pour chaque changement de programme.

## Interface sans microSD sur Topaz

Depuis le dossier nox, le profil RAM autonome embarque le programme init
et conserve le tactile physique et le compositeur DPU à deux couches.

```bash
./tools/build_ram_shell.sh
fastboot boot build-output/nox-boot-ram-shell-v1.img
```

Le noyau charge directement le fichier ELF inclus dans l’image. Il saute
l’initialisation SDHCI et le montage ext4, y compris si le lancement échoue.
Le shell ne dispose donc pas du stockage persistant de la microSD.
Reconstruire l’image après chaque changement de l’interface. Le diagnostic
Adreno se lance séparément et s’arrête avant le tactile.

## État actuel

- Le kernel sait détecter la première partition MBR de type Linux (`0x83`).
- Le montage ext4 en lecture seule et le chargement ELF compilent.
- Le kernel sait créer les mappings EL0, une pile utilisateur de 32 Kio, activer
  la MMU et entrer dans `/sbin/init` avec `eret`.
- Le propriétaire du Topaz a confirmé physiquement la chaîne microSD/ext4/ELF,
  l'écran d'accueil EL0 et le tactile simple contact. Les tests automatiques
  restent sous QEMU : ils ne prouvent pas à eux seuls le matériel physique.
- Après ses deux messages SVC, `init` dessine un shell graphique 1080x2400 dans
  le framebuffer partagé. Six cartes ouvrent des pages d'état, le bouton Back
  revient à l'accueil et un glissement vertical fait défiler la liste. Le test
  `sm6225_gfxtest` capture l'accueil, une page et l'état défilé sous QEMU ; il ne
  valide ni la microSD ni la dalle physique. Le shell et deux contacts physiques
  avec IDs distincts ont ensuite été confirmés séparément sur le téléphone.

## Partitionnement utilisé

```text
mmcblk0
├── mmcblk0p1 : 512 Mio FAT32 (bootfs)
└── mmcblk0p2 : 29 Gio ext4 (NOX_ROOT)
```

Sur la carte actuellement préparée, `mmcblk0p2` commence au secteur `1064960`.
Le kernel lit le MBR et découvre cette valeur ; elle n'est pas codée en dur.

> Les commandes de formatage effacent la partition visée. Vérifier attentivement
> le périphérique avant de les utiliser sur une autre carte.

```bash
sudo mkfs.ext4 -L NOX_ROOT /dev/mmcblk0p2
sudo mount /dev/mmcblk0p2 /mnt/nox-root
sudo mkdir -p /mnt/nox-root/{bin,sbin,etc,dev,proc,sys,tmp,var,root,usr/{bin,lib}}
```

## Installation du userspace

`nox-init` est un exécutable Rust `no_std`, sans libc, lié à `0x400000`. Après
`./build.sh qemu_virt debug` ou `./build.sh sm6225 debug`, l'installer avec :

```bash
sudo install -m 755 build-output/nox-init.elf /mnt/nox-root/sbin/init
sync
```

Le shell graphique et son renderer font actuellement partie de `/sbin/init` :
aucun `/bin/sh`, `/bin/ui` ou `/etc/inittab` séparé n'est encore nécessaire.
L'installation d'un nouvel userspace consiste donc à remplacer ce seul fichier.

Pour l'essai de double buffering DPU, construire le kernel et ce nouvel init
ensemble, puis remplacer `/sbin/init` avant de remettre la carte dans le
téléphone :

```bash
NOX_DPU_FLIP=1 ./build.sh sm6225 release
# Vérifier que /dev/mmcblk0p2 est bien la partition NOX_ROOT, puis :
sudo mount /dev/mmcblk0p2 /mnt/nox-root
sudo install -m 755 build-output/nox-init.elf /mnt/nox-root/sbin/init
sync
sudo umount /mnt/nox-root
```

Un ancien init reste compatible avec ce kernel, mais ignore le second alias et
continue la copie plein écran : il ne permet donc pas de valider le flip. Le
nouvel init conserve aussi l'ancien chemin pour les builds normaux et le repli
si les gardes DPU/SMMU refusent l'initialisation. Le propriétaire du Topaz a
ensuite confirmé physiquement le statut de flip dans la page Display, plusieurs
navigations carte/Back, le défilement et le tactile avec le nouvel init. Ce sont
des résultats visuels rapportés, pas des captures automatiques de registres ; le
multipoint physique n'a pas été confirmé séparément. Le test a utilisé uniquement
`fastboot boot`, sans flash.

Le 7 décembre 2026, l'init avec `NOX_DPU_OVERLAY=1` a été installé de la même
façon. Un test physique a confirmé l'affichage du curseur DMA0, son déplacement
pendant un glissement, sa disparition au relâchement et la navigation du shell.
Le premier essai a rencontré le timeout CMD8 SDHCI intermittent déjà connu ; le
second `fastboot boot` de l'image inchangée a réussi. Le repli CPU après une
erreur DMA0 et le multipoint physique n'ont pas été testés séparément.

Pour le shell à deux couches, construire et installer le kernel et l'init de la
même version, puis démarrer exclusivement avec `fastboot boot` :

```bash
NOX_DPU_COMPOSITOR=1 ./build.sh sm6225 release
# Après avoir vérifié que /dev/mmcblk0p2 porte bien le label NOX_ROOT :
sudo mount /dev/mmcblk0p2 /mnt/nox-root
sudo install -m 755 build-output/nox-init.elf /mnt/nox-root/sbin/init
sync
sudo umount /mnt/nox-root
fastboot boot build-output/nox-boot.img
```

VIG0 conserve la base du shell et DMA0 compose les contacts et traces depuis une
surface ARGB plein écran double-bufférisée. Les pixels restent calculés par le
CPU ; il ne s'agit ni d'une rasterisation Adreno ni d'une accélération 2D/3D
générale. Les commits VIG0/DMA0 ne sont pas atomiques et l'absence de tearing
n'est pas démontrée.

**Correction du 7 décembre 2026 :** un bug de `build.sh` supprimait la feature
Cargo `dpu_compositor`. Toutes les anciennes images étiquetées « compositeur »
contenaient donc le kernel par défaut. Leurs boots physiques réussis ont validé
le shell par défaut, appui/glissement/relâchement, deux contacts simultanés
avec IDs distincts, Display/Back et le défilement, mais **pas** le shell intégré
VIG0+DMA0. Le build vérifie désormais que le chemin compositeur demandé est bien
présent dans le binaire lié.

Le premier vrai kernel compositeur v6 a affiché `/sbin/init: out of memory` lors
de son essai physique du 8 décembre 2026, puis a atteint le shell après un nouvel
essai. Ce second démarrage ne prouve pas que VIG0 et DMA0 ont tous deux été
initialisés : un repli peut masquer une allocation partielle. La cause était
exacte : VIG0 réservait 16 Mio, les deux surfaces DMA0 32 Mio et le grand BSS de
secours de l'init arrondissait son allocation ELF à 16 Mio, soit la totalité du
heap de 64 Mio avant le texte, la pile et les temporaires du loader.

La version v7 supprime ce grand BSS : sans flip, l'init dessine directement dans
le framebuffer ABL ; après un échec de flip, le buffer hors écran existant est
copié dans ABL. Le loader accepte les `PT_LOAD` vides produits par l'éditeur de
liens, le kernel libère les allocations DMA0 partielles en cas d'erreur et trois
messages `[MEM]` indiquent le heap libre autour du chargement de l'init. Le build
rejette désormais un init dont les allocations buddy dépassent 4 Mio ; l'init v7
n'en demande que 32 Kio. Le repli ABL direct n'est pas synchronisé au vsync et
n'est pas présenté comme tear-free.

L'image et l'init correspondants sont archivés ensemble :

```text
build-output/nox-boot-compositor-build-v7.img
SHA-256 06fdeb2ffbf7e58450eba2f8731bc1ec308694c041902877b88b72366cfd7d72
build-output/nox-init-compositor-build-v7.elf
SHA-256 3ff22458097faba518edc78bbf4e6dddd307effe384186441ff0bcf2dc0e6b31
```

L'essai physique v7 a atteint le shell, mais le tactile ne répondait plus. Les
deux surfaces DMA0 utilisaient les alias EL0 `0x04000000` et `0x05000000`. Le
premier mapping de 15 Mio recouvrait le contrôleur SDHCI à `0x04784000` et surtout
le GENI SE2 du tactile à `0x04a88000` : l'activation de la MMU remplaçait ainsi
les mappings identity-mapped dont le kernel a besoin pour ces périphériques.

La v8 conserve l'ancien petit curseur DMA0 à `0x04000000`, mais déplace uniquement
les deux grandes surfaces du compositeur à `0x400000000` et `0x401000000`, au-dessus
des 4 Gio identity-mapped. La création de leur entrée L1 supplémentaire ne modifie
aucun mapping matériel. Le nouvel init est obligatoire avec ce kernel : un init v7
ne reconnaît pas les nouveaux alias. Les artefacts vérifiés sont :

```text
build-output/nox-boot-compositor-build-v8.img
SHA-256 bcbb3a36f3074b2afa69f4ca99e1734b5dad8e40c8f709f777d21743ae067380
build-output/nox-init-compositor-build-v8.elf
SHA-256 6b2949f2bf56744eaa21fdc95b55a9f5c397396055285f70979e8e7b5b5a36c6
```

Le staging `build-output/sdcard-v8-touchfix/` contient le nouvel init, les quatre
fichiers du zap et `qcom/a630_sqe.fw` inchangés. Son manifeste `SHA256SUMS` et le
budget ELF de 32 Kio ont été vérifiés. Avec la partition `NOX_ROOT` montée sur
`/mnt/nox-root`, installer puis tester sans flash avec :

```bash
sudo cp -a build-output/sdcard-v8-touchfix/. /mnt/nox-root/
sync
sudo umount /mnt/nox-root
fastboot boot build-output/nox-boot-compositor-build-v8.img
```

Ces firmwares sont seulement déposés sur la carte : le kernel ne les charge pas
encore et aucun appel PAS n'est exécuté. La correction des mappings a passé tous
les tests hôtes et les builds ARM64. Le 8 décembre 2026, le propriétaire a confirmé
physiquement le boot v8, l'affichage correct et le retour du tactile/navigation
avec le nouvel init sur microSD. Cela valide la correction des mappings et le
shell interactif, sans constituer un nouveau relevé des registres DMA0. Le repli
après une erreur DMA0 en cours d'utilisation et la récupération CMD8 restent à
exercer séparément.

Une variante indépendante `NOX_GPUCC_PROBE=1 ./build.sh sm6225 release` inventorie
les horloges et domaines d'alimentation nécessaires à l'Adreno, sans aucune
écriture. Elle lit 26 registres bornés de GPUCC et neuf de GCC (GPLL0, votes de
sortie, BIMC_GPU_AXI, MEMNOC_GFX et SNOC_DVM_GFX), soit 35 lectures au total,
puis s'arrête avant les écritures DPU, le tactile et la microSD. Elle n'accède
ni au GPU Adreno, ni au GMU, ni au SMMU Adreno et ne prétend déduire aucune
fréquence sans connaître les PLL, post-diviseurs et parents externes.

L'essai physique du 8 décembre 2026 avec l'image v2 a réussi les 35 lectures,
sans écriture : GFX3D et GMU étaient sur XO avec leurs racines désactivées, CX/GX
étaient éteints et les branches mesurées étaient inactives. Aucun accès direct au
GPU, GMU ou SMMU Adreno n'est sûr tant que cet état n'est pas résolu. Les valeurs
brutes GPLL0 restent valables, mais v2 décodait par erreur ACTIVE et LOCK_DET
dans `STATUS`. Pour ce PLL Lucid/Trion, ces bits sont dans `MODE` ; la fixture
physique `MODE=0xd8118005`, `USER=0x00000103`, `OPMODE=0`, `STATUS=0` signifie
actif et verrouillé, mais sortie/run désactivés.

L'image v3 corrigée a également réussi son essai physique le 8 décembre 2026.
GPLL0 a donné `MODE=0xd0118005`, actif=true, lock=true, sortie=false et vote=true.
Les deux PLL GPUCC et les racines RCG restaient éteintes, CX/GX étaient toujours
hors tension, et MEMNOC avait son vote à un tout en conservant son bit clock-off
à un. Aucun vote isolé n'est donc interprété comme un chemin mémoire GPU utilisable.
L'examen des types de PLL GPUCC a ensuite révélé le même défaut latent dans leur
décodeur : PLL0 est Zonda, PLL1 est Lucid, et tous deux rapportent ACTIVE/LOCK_DET
dans `MODE`. Leurs mesures physiques nulles ne changent pas.

La correction de ce second décodeur est archivée dans
`build-output/nox-boot-gpuclocks-readonly-v4.img`, SHA-256
`b12f93582e0c4eaa709851876e31762795a4debe711c60ca275b7e4ca31eb849`, et attend
son premier essai physique. Les versions v3, v2 et GPUCC seule v1 restent archivées
séparément. Ce diagnostic n'active aucune horloge ou alimentation et ne constitue
pas encore du rendu Adreno.

Le plan RCG purement logiciel, distinct de l'image v4 archivée, encode aussi les
plus basses entrées de la table Linux : GFX3D avec `CFG=0x100` si le parent
PLL0_OUT_MAIN est prouvé à 320 MHz, et GMU avec `CFG=0x505` si GPLL0_OUT_MAIN est
prouvé à 600 MHz. Le chemin Topaz distinct de MeowOS est aussi représenté :
GFX3D à 300 MHz avec `CFG=0x503` (GPLL0/2), sans GPU PLL0. Ce n'est ni une entrée
de la table Linux ni une fréquence physiquement mesurée par Nox. Chaque plan
exige une racine arrêtée et sans opération en cours, puis
décrit CFG, UPDATE, attente bornée, ROOT_EN et attente bornée du démarrage. Il ne
contient aucune activation de PLL, branche, GDSC, GPU, GMU ou SMMU. Les fréquences
d'entrée sont des exigences issues de la référence Linux, pas des mesures Nox.
Quatorze tests GPUCC et onze tests GCC valident notamment ces encodages sans MMIO.

Un second plan, limité à CX puis GX, n'accepte que l'état froid mesuré par v3 :
domaines collapsés/éteints et clamp GX actif. Il décrit la libération de CX avec
attente sur `GDS_HW_CTRL`, puis le pulse de reset GX, la libération du clamp et
la sortie de collapse GX avec attente sur son propre `GDSCR`. Les délais et polls
sont bornés. Tout état partiellement transitionné ou déjà alimenté est refusé au
lieu de déclencher un power-cycle implicite. Cinq tests vérifient ces opérations.
Leur type ne permet aucune adresse GPU, GMU, SMMU ou commande SCM. Le plan pur
reste sans MMIO ; son exécuteur opt-in est séparé du diagnostic read-only.

La variante `NOX_GPU_POWER_PROBE=1 ./build.sh sm6225 release` est le premier
diagnostic Adreno mutable. Elle exécute uniquement ce plan froid CX/GX dans
GPUCC : cinq read-modify-write, deux polls bornés à 2 000 lectures espacées de
1 µs, et les courts délais prescrits. Elle refuse tout état initial autre que
celui mesuré : domaines collapsés/éteints et clamp GX actif. Elle ne modifie
aucun bus, PLL, RCG ou branche et n'accède ni au GPU Adreno, ni au GMU, ni au
SMMU Adreno, ni à SCM. Elle s'arrête avant les écritures DPU, le tactile et la
microSD. Après une erreur, elle n'effectue aucun power-off ou retry implicite.
Même un succès ne prouve que l'état d'alimentation CX/GX attendu, pas un GPU
opérationnel. La suite complète hôte/QEMU et le build release passent.

L'image `build-output/nox-boot-gpupower-cold-v1.img` est archivée avec le SHA-256
`e62078c0c5679df82e58b731ff8571b363f533ea595093b34eaacc90ec1de5b0`, et son kernel
`build-output/nox-kernel-gpupower-cold-v1.elf` avec le SHA-256
`d73b765b65558a338be4e66b6518cd0345d8270bef56e0d88e3b60a74cc124e0`. Son essai
physique du 8 décembre 2026 par `fastboot boot`, sans flash ni modification de
la microSD, a réussi. Le garde-fou a accepté l'état froid initial, CX/GX sont
passés à power-on, le clamp GX a été relâché et le reset GX a donné `0 -> 0`.
Les polls CX/GX ont pris 1/2 lectures. Les valeurs finales étaient CX
GDSCR/status `0xf8222000/0x80001fe0`, GX GDSCR `0xf8222000` et clamp zéro.
Cela valide uniquement l'alimentation CX/GX, pas les horloges, le firmware ou
le rendu.

La variante `NOX_GPU_BUS_PROBE=1 ./build.sh sm6225 release` est un diagnostic
distinct limité à GCC. Elle vote la source GPLL0 principale vers GPUCC, puis
active BIMC_GPU_AXI, MEMNOC_GFX et SNOC_DVM_GFX avec quatre écritures masquées
préservant les autres bits. Elle n'écrit jamais GPLL0 MODE/OPMODE : la source
GPU est une branche votable, qui n'exige pas de changer les bits globaux
output/run. La source GPLL0 et BIMC utilisent un délai de 10 µs ; seuls MEMNOC
et SNOC ont un poll clock-off, borné à 200 lectures espacées de 1 µs. Aucun
write n'est autorisé si GPLL0 n'est pas actif, verrouillé et déjà voté. Le
readback de requête BIMC n'est pas présenté comme un verdict halt-bit. Cette
image ne change ni GPUCC, ni CX/GX, ni RCG, ni GPU/GMU/SMMU/SCM, n'a aucun
rollback implicite et s'arrête avant CX/GX, DPU, tactile et microSD. Onze tests
GCC couvrent les décodeurs et ce plan.

Les artefacts `build-output/nox-boot-gpubus-gcc-v1.img` et
`build-output/nox-kernel-gpubus-gcc-v1.elf` ont respectivement les SHA-256
`d1058c5e6fe7ac90a9268e6979d6fcd845a6a6c8eaa62c9fd9a728208fd0b8e3` et
`285078b203e199291b34237a363cffbc42162d580a7d66ebc3de86b8770083a7`. Son essai
physique du 8 décembre 2026 par `fastboot boot` s'est arrêté sur MEMNOC_GFX à
l'offset `0x3600c` : après les 200 polls, la valeur observée restait
`0x80004221`. Le bit de vote/requête était déjà présent, mais le bit 31
clock-off restait actif et le read-modify-write n'a produit aucun changement
visible. Les écritures de vote source GPLL0 et de BIMC avaient déjà été
exécutées ; SNOC n'a pas été activé et aucune étape GPUCC ou Adreno n'a suivi.
Aucun rollback n'a été tenté. Ce timeout est un prérequis non satisfait, pas
la preuve d'un bus mémoire utilisable : les RCG, le firmware, le SMMU et PM4 ne
doivent pas supposer que MEMNOC est actif.

La variante `NOX_RPM_PROBE=1 ./build.sh sm6225 release` inventorie strictement
en lecture le transport RPM SMD/GLINK nécessaire aux futures requêtes VDDCX et
gfx-mem. Sur SM6225, ce chemin utilise SMD RPM et non un votant BCM RPMh. La
sonde lit la TOC `grt0` à la fin du message RAM `0x045f0000..0x045f7000`,
valide au maximum 20 entrées, puis lit uniquement les en-têtes validés des FIFO
`ap2r` et `r2ap`. Elle effectue au maximum 66 lectures de mots alignés et
indique si les deux FIFO sont totalement intactes. Elle n'envoie aucune
commande GLINK version/open, n'écrit aucune FIFO, ne demande aucune ressource
et ne déclenche pas le doorbell APCS. Une FIFO déjà utilisée interdit une
seconde négociation : la référence MeowOS en lecture seule documente un crash
du RPM et du SoC après une telle renégociation. Des FIFO intactes sont un
prérequis rapporté, pas une garantie de réussite d'un futur handshake. Huit
tests hôtes couvrent les bornes, le nombre exact de lectures, les entrées
invalides, dupliquées ou absentes et la détection des en-têtes utilisés.

Les artefacts `build-output/nox-boot-rpm-readonly-v1.img` et
`build-output/nox-kernel-rpm-readonly-v1.elf` ont respectivement les SHA-256
`44ddf2f326b1d3a5dd237a75d9fecc44512e19a840182e9f25c4f349fafb0b6b` et
`e72ef8ecfc0a54511644b6b2365674a8177fa7ee85418ccbcdf4a69ea6d77ad3`. Son
exécution physique du 2026-12-09 a décodé 10 entrées de TOC, AP2R à `0x200` et
R2AP à `0x900`, avec une zone de données de `0x6f8` chacune ; les quatre mots
head/tail étaient nuls. Le verdict kernel `BOTH FIFOS UNTOUCHED=TRUE` exige ces
quatre zéros et lève la contradiction des chiffres OCR de la transcription photo.
Aucun handshake ni aucune écriture n'a suivi.

Un plan de ressources pur, sans transport ni exécution matérielle, consigne le
mappage exact : `sm6225.dtsi` inclut `qcom,sm6115.h` et sélectionne
`qcom,sm6115-bimc`. Le chemin gfx-mem relie donc le nœud BIMC 4 au nœud EBI 6 ;
les IDs 0/165/266 du provider GPU virtuel ne s'appliquent pas. La ressource
esclave RPM d'EBI est `slv` id 0 et l'horloge BIMC est `clk2` id 0. L'OPP GPU à
320 MHz exige VDDCX `rwcx` id 0 au niveau low-SVS 64 et contribue pour
1 068 359 kHz au maximum BIMC agrégé dans chaque contexte. Cette contribution
doit être combinée avec celles des autres clients, jamais écrite seule comme un
vote global. Seize tests hôtes couvrent les descripteurs, conversions, bornes,
dépassements, mots exacts des requêtes RPM de 40/44 octets et décodage strict des
réponses. Ce dernier n'accepte un acquittement `msg#` correspondant qu'après
validation de toutes les longueurs et de tous les enregistrements ; identifiant
absent, dupliqué ou différent, erreur RPM `err` et type inconnu sont rejetés. La
sérialisation n'effectue aucune opération de transport.

Un plan de handshake GLINK distinct fournit la machine d'état de contrôle. Son
constructeur refuse tout head/tail AP2R ou R2AP non nul avant de
produire l'action initiale VERSION(1). Il encode OPEN(lcid=1, "rpm_requests"),
accepte les deux ordres d'arrivée de l'OPEN distant et de l'OPEN_ACK local, puis
produit l'OPEN_ACK du canal distant. Un VERSION_ACK identique reçu en doublon
pendant l'ouverture est ignoré sans réponse. Les OPEN RPM valides répétés sont
acquittés et le dernier RCID RPM est conservé pour ce diagnostic de contrôle ;
l'exécuteur de requête unique refuse ce canal ambigu au lieu de deviner un RCID.
Un OPEN
valide pour un autre service est consommé sans acquittement ni changement de
l'état RPM. Versions ou features non prises en charge, mauvais identifiant de
canal local, trames de données et commandes inattendues provoquent un échec
terminal ; Nox ne vide jamais une commande inconnue. Ce plan pur ne contient lui-même aucune écriture
FIFO/MMIO, doorbell APCS, boucle de timeout ou requête de ressource RPM. Quinze
tests hôtes couvrent ses mots exacts, le dimensionnement et le décodage bornés
des trames, le garde-fou des FIFO vierges, les OPEN répétés et les deux ordres
d'ouverture. Un plan de transport pur calcule les
disponibilités TX/RX avec wrap-around, réserve des écritures alignées en gardant
une case libre, décrit les copies en deux segments et valide la consommation RX
complète. Il encode TX_DATA sans fragmentation sur le canal local 1 avec intent
zéro : les chunks RPM de 40/44 octets occupent exactement 56/64 octets de FIFO.
Le décodage RX vérifie le canal distant, rejette continuations, fragments,
longueurs invalides et chunks de plus de 256 octets, puis exclut le padding
d'alignement. Douze tests hôtes couvrent wrap-around, capacité et mots TX_DATA
exacts. Ce module ne lit ni n'écrit la FIFO, ne met pas à jour head/tail et ne
déclenche aucun doorbell. Un composeur de pipeline pur relie désormais ces
étapes : la préparation échoue tant que les deux conditions d'ouverture ne sont
pas réunies, conserve l'identifiant distant négocié et valide la transaction en
attente lors de la réponse. Seule une trame complète, non fragmentée, sur
ce canal et avec un `msg#` correspondant sans erreur produit une complétion et
sa longueur alignée de consommation RX. Mauvais canal ou identifiant, erreur RPM
et fragment ne donnent ni complétion ni autorisation d'avancer RX. Sept tests
d'intégration couvrent ce chemin combiné ; leur harnais hôte exécute 49 tests en
incluant les suites des modules sous-jacents. La variante de handshake seul
ci-dessous n'invoque pas ce pipeline de transactions de ressources.

La variante exclusive `NOX_RPM_HANDSHAKE_PROBE=1 ./build.sh sm6225 release`
exécute uniquement le contrôle GLINK. À chaque boot, elle refait l'inventaire
borné, exige quatre compteurs FIFO nuls et les relit immédiatement avant la
première écriture. Elle envoie VERSION(1), traite VERSION ou VERSION_ACK, ouvre
`rpm_requests` sur LCID 1, acquitte le canal distant et s'arrête dès que les deux
conditions d'ouverture sont réunies. Les phases version et ouverture ont chacune
une borne de 1000 polls. Les copies AP2R utilisent deux segments validés avec
wrap, `dsb sy`, publication du head, puis uniquement le bit mailbox RPM 0 à
l'adresse physique `0x0f111008` (base globale `0x0f111000`, offset IPC 8). Le tail
R2AP n'avance qu'après validation de l'événement et réussite de toutes les
réponses requises. Trames inconnues, malformées, fragmentées ou de données ne
sont jamais purgées ; erreur et timeout n'entraînent aucun retry. Cette image
n'appelle aucun exécuteur TX_DATA, requête VDDCX/EBI/BIMC, RCG, SMMU, zap ou PM4,
et s'arrête avant DPU, tactile et microSD. Vingt-quatre tests de session, de
requête unique et de séquence fixe couvrent les deux
ordres d'ouverture, un VERSION_ACK dupliqué après OPEN sans nouvelle écriture TX,
un OPEN GLINK_SSR sans acquittement et avec conservation du RCID RPM, les wraps
TX/RX, le refus initial d'une FIFO utilisée, les trames inconnues ou tronquées, la conservation
RX après échec de réponse, l'acquittement strict d'une requête, les erreurs sans
retry, le timeout exact, le refus d'un RCID ambigu, l'ordre exact de trois requêtes,
les deux wraps FIFO et l'arrêt après un mauvais ACK à chaque étape ; leur harnais combiné
exécute 77 tests après ajout du plan bus à sept requêtes et de son test d'arrêt à chaque étape.

Les artefacts v1 `build-output/nox-boot-rpm-handshake-v1.img` et
`build-output/nox-kernel-rpm-handshake-v1.elf` ont respectivement les SHA-256
`1daaaa8cf887e8d9de5d75a8e8f8fc508379138eb61f6217076eb66bf47dcaa7` et
`b9fc04bb5f50c841b5943deb3c58f970a625918773e13d31e6556149d1695b`. Son exécution
physique du 2026-12-09 s'est arrêtée sur `HANDSHAKE(UnexpectedEvent)`, sans retry,
purge de FIFO ni vote de ressource. La v2 conservait la même machine d'états et a
enrichi cette erreur. Son exécution physique du 2026-12-11 a rapporté
`UnexpectedEvent { phase: AwaitOpen, event: VersionAck }`. Ses artefacts sont
`build-output/nox-boot-rpm-handshake-diag-v2.img` (SHA-256
`d7acd2e7fc7774a9a1268e0201add9c4d74dac291a6073fee17108fd6440da00`) et
`build-output/nox-kernel-rpm-handshake-diag-v2.elf` (SHA-256
`a529489adfdd83c782971ff12c4e118d07702356fee0d7fb0ce4b12546881122`).
La v3 accepte uniquement un VERSION_ACK identique pendant AwaitOpen comme no-op,
conformément aux deux références ; toute négociation différente reste terminale et
aucune réponse supplémentaire n'est envoyée. Ses artefacts sont
`build-output/nox-boot-rpm-handshake-diag-v3.img` (SHA-256
`7539978294c6e3aa50d809cfe530b871ebf4c10b61a267a44d18655ac399e50c`) et
`build-output/nox-kernel-rpm-handshake-diag-v3.elf` (SHA-256
`580d4f9970b1d857e2166c9b9c37d1e67201d9b8e8166eabb9463090640af3db`).
Son exécution physique du 2026-12-11 a franchi le VERSION_ACK dupliqué puis
s'est arrêtée sur `WrongChannel`, toujours sans retry, purge ni vote de ressource.
La v4 conserve toutes les transitions et distingue `DuplicateOpen`, avec les deux
identifiants de canal, de `WrongChannel`, avec le nom reçu et sa longueur. Ses
artefacts sont `build-output/nox-boot-rpm-handshake-diag-v4.img` (SHA-256
`d8c489f79e3b19301917e5419ad816584128dee67ed5c0c29d4b72a3308a1173`) et
`build-output/nox-kernel-rpm-handshake-diag-v4.elf` (SHA-256
`dcfdcc1c0884c282bca6c4164fb5a3fb2111a635b1ae68bd47c125fcbccb95c0`).
Son exécution physique du 2026-12-11 a identifié `DuplicateOpen` pour le RCID 2
suivi du RCID 3, mais cette erreur ne conservait pas le nom du second canal. La
v5 acquittait les OPEN répétés uniquement pour le nom RPM et refusait les autres
services. Son exécution physique a ensuite identifié le RCID 3 comme `GLINK_SSR`,
de longueur 10 ; aucun OPEN_ACK n'a été envoyé pour ce service. Ses artefacts sont
`build-output/nox-boot-rpm-handshake-diag-v5.img` (SHA-256
`59b4b3650cdaaebf94ed29b36f4dd617674ce8938a679b38a1e8a826bfba707f`) et
`build-output/nox-kernel-rpm-handshake-diag-v5.elf` (SHA-256
`c655997ca6b350269252b0be0d9ed06799e6fff4478fe522284a504b56fa6b99`).
La v6 consomme un OPEN valide d'un autre service sans acquittement ni changement
de l'état RPM, en conservant le RCID RPM 2. Ses artefacts sont
`build-output/nox-boot-rpm-handshake-diag-v6.img` (SHA-256
`cfd549dc4e2a0bd7eb22640f5ef9c1927ff17e17fa9a5a57aa924a561727fb65`) et
`build-output/nox-kernel-rpm-handshake-diag-v6.elf` (SHA-256
`d3ee7355a2752031e8bd3b7587f06a64d40f889eefb66c63297d089cfb9950cc`).
Son exécution physique du 2026-12-11 a réussi : RCID RPM 2, LCID 1, polls
version/open 2/5, quatre trames TX et cinq RX, head AP2R final `0x30` et tail
R2AP final `0x48`. La séquence exacte était VERSION, VERSION_ACK dupliqué, OPEN
RPM 2, OPEN GLINK_SSR 3 puis OPEN_ACK local. Aucune requête de ressource, retry
ou purge de FIFO n'a suivi, et la sonde s'est arrêtée avant DPU, tactile et microSD.

La variante exclusive `NOX_RPM_VDDCX_ENABLE_PROBE=1 ./build.sh sm6225 release`
prépare la première transaction de ressource, isolée de toutes les autres sondes.
Après le même handshake validé, elle draine les contrôles en file puis exige RX
vide, une attente de 1 ms et une seconde lecture RX vide. Un seul OPEN RPM observé
autorise alors l'unique requête active `rwcx[0] swen=1` avec `msg_id=1` : paquet RPM de 40
octets dans une trame FIFO TX_DATA de 56 octets. Cet ordre suit la référence
Linux `rpmpd_power_on()`, relue sans modification : l'enable précède tout corner
optionnel. L'attente de réponse est bornée à 1000 ms. Seule une trame TX_DATA
complète et non fragmentée sur le RCID négocié, contenant un `msg#` exact et sans
erreur RPM, est acceptée. Le tail R2AP n'avance qu'après toutes ces validations.
Mauvais RCID ou message, erreur RPM, fragment, troncature, timeout et OPEN RPM
répété arrêtent sans seconde émission ni purge de FIFO. Un OPEN postérieur à la
dernière lecture RX avant TX ne peut pas être exclu atomiquement ; il est rejeté
sans consommation RX ni retry. Aucun LOW_SVS, vote EBI/BIMC, GPUCC, SMMU, zap ou
PM4 ne suit, que la requête réussisse ou échoue ; la sonde s'arrête avant DPU,
tactile et microSD. Les artefacts v2 corrigés sont
`build-output/nox-boot-rpm-vddcx-enable-v2.img` (SHA-256
`dccde857e2949c10ee9449d6e8b03492a705a502bb14925416fd1f8fd6206959`) et
`build-output/nox-kernel-rpm-vddcx-enable-v2.elf` (SHA-256
`2a710da231ee86f9b749b56a1c094452341c2fb1239d5d7b2a714e9a4dfb2fa5`).
Deux builds release ont produit des hashes identiques et toute la suite hôte/QEMU
a réussi. L'exécution physique du 2026-12-11 via `fastboot boot` a renvoyé
`[DONE]` : RCID 2, LCID 1, `msg#=1`, réponse FIFO de 40 octets, polls
version/open/request 2/5/2 et cinq trames TX/six RX. Cela prouve l'acquittement
exact de l'enable actif, pas le power-up complet, les horloges ni le rendu GPU.
Aucun autre vote ni accès GPU n'a suivi. La transcription OCR des head/tail
finaux était incohérente avec le modèle hôte déterministe ; ces deux valeurs ne
sont donc pas enregistrées comme exactes. La v1, jamais bootée, ne drainait pas
les contrôles en file : elle est remplacée et ne doit pas être testée. Pour
reproduire la v2 sans flash, téléphone en fastboot :

```bash
fastboot boot build-output/nox-boot-rpm-vddcx-enable-v2.img
```

La variante exclusive `NOX_RPM_VDDCX_LOW_SVS_PROBE=1 ./build.sh sm6225 release`
enchaîne exactement trois requêtes sur un handshake frais : `rwcx[0] swen=1`
actif avec `msg_id=1`, `rwcx[0] vlvl=64` actif avec `msg_id=2`, puis
`rwcx[0] vlvl=64` sleep avec `msg_id=3`. Avant chaque envoi, elle recommence le
drain des contrôles, la quiescence RX vide/1 ms/RX vide et la vérification d'un
RCID unique. Seul l'ACK exact et sans erreur du message courant autorise la
requête suivante. Toute erreur rapporte l'index de requête, le `msg#` et le
nombre d'ACK déjà validés, puis interdit toutes les requêtes suivantes, tout
retry et toute purge de FIFO. Cargo refuse aussi d'activer cette feature avec la
sonde enable-only, même sans passer par `build.sh`. Aucun vote EBI/BIMC, accès
GPUCC, SMMU, zap ou PM4 n'existe dans ce chemin. Les artefacts v2 sont
`build-output/nox-boot-rpm-vddcx-low-svs-v2.img` (SHA-256
`38f65fdf6f3105129e15231c8f5a838a49139ab455a5e23193c4e0900fe0c20e`) et
`build-output/nox-kernel-rpm-vddcx-low-svs-v2.elf` (SHA-256
`28975dfc838dad9ca7c0c84357ae40fae1bac55c7f7ef37f0bca763828af9221`). Deux
builds release ont produit des hashes identiques et toute la suite hôte/QEMU a
réussi. L'exécution physique du 2026-12-12 via `fastboot boot` a renvoyé
`[DONE]` : RCID 2, LCID 1, trois ACK exacts de 40 octets pour `msg#1/2/3`, deux
polls de requête à chaque étape, polls version/open 2/5, sept trames TX et huit
RX, head AP2R final `0xd8` et tail R2AP final `0xc0`. Aucun autre vote n'a suivi.
Cela prouve les trois acquittements RPM exacts, pas MEMNOC, les horloges GPU, le
firmware, le SMMU, PM4 ou le rendu. La v1, jamais bootée, n'avait pas le refus
Cargo des features simultanées : elle est remplacée et ne doit pas être testée.

La variante exclusive `NOX_RPM_GPU_BUS_VOTE_PROBE=1 ./build.sh sm6225 release`
enchaîne exactement sept requêtes pour le plus bas OPP. Les messages 1 à 3 sont
la séquence VDDCX ci-dessus. Les messages 4/5 envoient EBI `slv[0] bw=0` en
actif/sleep, valeur U64 : ce chemin vote uniquement la moyenne et le DT ne
fournit pas `opp-avg-kBps`, donc ce zéro ne prétend pas que le pic GPU est nul.
Les messages 6/7 envoient BIMC `clk2[0] KHz=1068359` en actif/sleep, valeur U32,
conformément à `RPM_ALWAYS_TAG` au plus bas OPP. Nox n'a actuellement aucun autre
client AP BIMC : cette valeur fixe est donc son agrégat AP complet, mais tout
nouveau client Nox imposera une réagrégation. L'exécuteur const-générique partagé
conserve drain, quiescence, RCID unique, émission unique, ACK exact et absence
de retry pour chaque message. Un mauvais ACK à l'une des sept étapes interdit
toutes les suivantes ; notamment un échec EBI actif empêche EBI sleep et les deux
votes BIMC. Aucun accès MEMNOC, GPUCC, SMMU, zap ou PM4 n'existe dans cette image,
qui s'arrête avant DPU, tactile et microSD. Cargo et `build.sh` refusent sa
combinaison avec les sondes VDDCX autonomes et les autres diagnostics.

Le harnais de 77 tests vérifie chaque trame encodée et prédit, pour sept ACK
immédiats, des tailles TX `[56,56,56,64,64,56,56]`, un head AP2R final `0x1c8`,
un tail R2AP final `0x160`, 11 trames TX/12 RX et 11 doorbells. Ce sont des
attendus du modèle hôte, pas des mesures physiques. Toute la suite hôte/QEMU
réussit. Deux builds release ont produit des artefacts identiques :
`build-output/nox-boot-rpm-gpu-bus-vote-v1.img` (SHA-256
`ea406cf2804ec5b31a5be276eddda80999591246775a21a56c76af524a641263`) et
`build-output/nox-kernel-rpm-gpu-bus-vote-v1.elf` (SHA-256
`8646f01453da47c71bf9cfc0087c9c9f5a0a6f6899c7569fe418f7f6d876c6a0`).
Le journal Topaz transmis le 13 décembre 2026 confirme sept ACK exacts,
RCID 2, LCID 1, 40 octets et deux lectures par réponse. Les compteurs
version/ouverture valent 2/5, TX/RX 11/12 et les index finaux 0x1c8/0x160.

### Test des horloges GCC après les sept ACK

Depuis le dossier `nox`, démarrer sans flash, une image par passage dans ABL.
Commencer par la variante sans intervention sur CX/GX.

```bash
fastboot boot build-output/nox-boot-rpm-gcc-v1.img
```

Si MEMNOC reste à `0x80004221` ou si SNOC expire, revenir dans le bootloader
et comparer avec la variante qui allume CX/GX avant les écritures GCC.

```bash
fastboot boot build-output/nox-boot-rpm-power-gcc-v1.img
```

Photographier les lignes RPM, PWR (si présente), GCC et STOP ou DONE.
Un échec RPM ou GPLL0 doit être analysé avant de poursuivre. Aucun retour
automatique à l’état initial. Les deux images s’arrêtent volontairement avant
le shell. DONE valide les lectures GCC sans prouver le rendu Adreno.

Pour reconstruire, utiliser `NOX_GPU_PATH=gcc ./build.sh sm6225 release` ou
`NOX_GPU_PATH=power_gcc ./build.sh sm6225 release`. Chaque compilation écrit
`build-output/nox-boot.img`.

Les deux essais physiques ont confirmé les sept ACK. Sans mise sous tension
CX/GX, le dernier poll de MEMNOC a lu `0x80004221` puis la capture d’arrêt
a lu `0x4221`. Avec CX/GX, les compteurs d’alimentation valent 1/2, le clamp
est levé et MEMNOC/SNOC répondent en 1/1 lectures. Les valeurs finales
BIMC/MEMNOC/SNOC sont `0x1/0x2221/0x1`.

### Horloge GMU après validation GCC

Depuis `nox`, démarrer l’image de diagnostic sans flash.

```bash
fastboot boot build-output/nox-boot-rpm-gmu-v1.img
```

Cette variante reprend RPM → CX/GX → GCC. Photographier les lignes GPLL0
L/ALPHA, GMU CMD/CFG/CX et le dernier DONE ou STOP. La cible de 200 MHz
est déduite des diviseurs. Aucune mesure de fréquence ni commande Adreno.
Les trois compteurs correspondent à UPDATE, ROOT et CX_GMU. Aucun retour
automatique à l’état initial. Redémarrer via ABL après l’essai.
Reconstruction avec `NOX_GPU_PATH=gmu ./build.sh sm6225 release`.

Le test physique GMU confirme L/ALPHA = 0x1f/0x4000. CMD/CFG/CX passent de
0x80000000/0/0x80004220 à 2/0x505/0x4221 en une lecture par étape.

### Horloge GFX3D et interfaces AHB et CXO

Depuis `nox`, démarrer sans flash avec la commande suivante.

```bash
fastboot boot build-output/nox-boot-rpm-gfx3d-v1.img
```

Après validation GMU, la sonde demande GPLL0 divisé par deux, soit 300 MHz
nominaux. Cette configuration expérimentale évite de programmer les PLL GPU.
Photographier les lignes GFX CMD/CFG/GX et AHB/CXO avant et après, ainsi que
le dernier DONE ou STOP. Les trois compteurs indiquent les lectures UPDATE,
ROOT et CXO. La relecture de GX confirme uniquement la demande d’activation.
Aucun rendu ni retour automatique au shell. Redémarrer via ABL après l’essai.
Reconstruction avec `NOX_GPU_PATH=gfx3d ./build.sh sm6225 release`.

Sur Topaz, le test physique GFX3D a donné CMD/CFG/GX = 2/0x503/0x4221,
AHB et CXO à 1 et les trois compteurs à 1.

### Premières lectures Adreno

Depuis le dossier `nox`, démarrer sans flash.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-v1.img
```

La sonde reprend la séquence d’alimentation et d’horloges puis lit le cœur
Adreno sans écrire dans ses registres. Une lecture matérielle peut bloquer.
Photographier les lignes RD et leurs valeurs, même si la dernière reste
sans réponse. Une progression du compteur CP ne prouve aucun rendu.
L’ancien texte « Reboot via ABL » était une consigne fixe. NOX ne détecte
pas le chargeur et ne redémarre pas automatiquement. Revenir manuellement
en mode fastboot pour le prochain essai.
Reconstruction avec `NOX_GPU_PATH=adreno ./build.sh sm6225 release`.

Le premier relevé physique donne STATUS = 1 et une progression du compteur
de 25 589 unités. Les contrôles SQE et ring valent zéro. Vérifier à nouveau
l’adresse READPOINTER attendue à 0x5902018, transcrite 0x5902010.

### Inventaire des routes mémoire Adreno

Depuis le dossier `nox`, démarrer sans flash.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-smmu-v1.img
```

La sonde reprend le test Adreno puis demande l’horloge HLOS1 dans GPUCC.
Elle lit les registres globaux et les routes du SMMU sans les modifier.
Photographier READPOINTER, HLOS1, les lectures SMMU, les lignes SID et le
dernier DONE ou STOP. Une lecture peut bloquer. Les trois nombres finaux
comptent les correspondances pour SID 0, 1 et 2. Zéro indique une absence
de correspondance explicite. Aucun rendu ni retour automatique au shell.
Reconstruction avec `NOX_GPU_PATH=smmu ./build.sh sm6225 release`.

Le test physique a confirmé HLOS1 à 1 en une lecture. Les quatre groupes
ne couvrent aucun des trois SID. Le bit USFCFG de sCR0 vaut 1, donc un flux
sans correspondance provoque une faute. Aucune commande GPU n’a été envoyée.

### Banque de contexte 0 du SMMU Adreno

Depuis le dossier `nox`, démarrer sans flash.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-cb0-v1.img
```

La sonde affiche les quatre couples SMR/S2CR. Si la configuration correspond
au relevé et qu’aucune traduction valide ne vise CB0, elle lit les capacités,
la configuration et les indicateurs de faute sans les effacer. Photographier
les lignes RPTR, G0 à G3 et les dernières lectures jusqu’à DONE ou STOP.
En cas de blocage, conserver la dernière adresse RD puis revenir en fastboot.
Reconstruction avec `NOX_GPU_PATH=cb0 ./build.sh sm6225 release`.

Sur Topaz, les quatre SMR valent zéro. CB0 est désactivée, sans route
ni faute signalée. ID2 vaut 0x5511 et indique la prise en charge des pages
de 4 Kio. Le décalage RPTR de 8216 octets correspond bien à 0x2018.

### Mémoire virtuelle Adreno et activation isolée de CB0

Depuis le dossier `nox`, démarrer sans flash.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-vm-v1.img
```

Cette variante écrit dans le SMMU. Elle réserve 64 Kio, construit trois
tables, prépare un anneau PM4 en lecture seule et une page de résultat
accessible en écriture. Elle configure CB0, invalide les traductions de
l’ASID 1 et attend la synchronisation avant activation. Les flux GPU restent
déconnectés. Aucune commande ne part vers le GPU. DONE confirme la relecture
des registres, sans valider le parcours matériel des tables.

Photographier les lignes depuis VM ROOT, y compris WR, SCTLR, GFSR et FSR.
Une opération matérielle peut bloquer. La sonde laisse les changements en
place jusqu’au redémarrage manuel en fastboot. Reconstruction avec
`NOX_GPU_PATH=vm ./build.sh sm6225 release`.

Sur Topaz, la v1 s’est arrêtée après MAIR, avant activation. FSR=0x400
indique FORMAT=2 sans bit de faute. La v2 isolée corrige cette interprétation
dans `build-output/nox-boot-rpm-adreno-vm-v2.img`.

### Activation CB0 et essai temporaire des flux 0 et 1

Depuis `nox`, démarrer directement la variante combinée sans flash.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-route-v1.img
```

Elle inclut la correction et vérifie CB0 avant de raccorder temporairement
les flux 0 et 1 via le groupe 0. Elle contrôle la route après 100 µs puis
tente de la retirer et de restaurer la destination initiale. En cas d’échec
du retrait, CB0 reste la destination. Le flux 2 reste inchangé. Aucun paquet
PM4 envoyé. Photographier les lignes depuis VM ROOT jusqu’au dernier STOP
ou DONE, avec G0 final, SCTLR, GFSR et FSR. Redémarrer manuellement en
fastboot après le test. Construction avec `NOX_GPU_PATH=route ./build.sh sm6225 release`.

La transcription du premier test indique SCTLR=7 après écriture de 0x1007.
L’arrêt précède le routage. La correction accepte ces deux valeurs pour
ce test à ASID unique et contrôle TTBR0 après activation. La variante
sans firmware est `build-output/nox-boot-rpm-adreno-route-v2.img`.

### Préparation SQE et routage temporaire

Depuis `nox`, démarrer la variante combinée sans flash.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-sqe-v1.img
```

Cette image contient le firmware SQE du dépôt local. Elle le prépare en
mémoire en lecture seule puis teste CB0 et le routage temporaire. Elle ne
démarre pas le SQE. Photographier le bas de l’écran depuis SQE ou VM ROOT,
en gardant les lignes CB0, ASIDPNE et G0 final. Si la sonde bloque plus tôt,
photographier la dernière ligne visible. Redémarrer manuellement en fastboot.
Reconstruction avec `NOX_GPU_PATH=sqe ./build.sh sm6225 release`.

### Test combiné des registres Adreno et du routage

Depuis `nox`, construire les deux images avec `./tools/build_adreno.sh`.
La première commande ci-dessous démarre le test complet sans flash.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-preflight-v1.img
```

Le test prépare SQE, les métadonnées ZAP et le segment B02. ZAP reste dans
le tas du noyau, hors des pages du GPU. Aucun appel à TrustZone. Les 312
mots PM4 en mémoire décrivent un motif de 16 × 16 pixels et deux marqueurs.
Le processeur de commandes reste arrêté. Aucun motif ne doit apparaître.

Avant de raccorder les flux, NOX exige des registres CP initialement à zéro.
Il écrit les adresses SQE et ring ainsi que le contrôle du ring, vérifie
les valeurs puis tente de les remettre à zéro. Un échec arrête la séquence
avant le routage. Une lecture ou écriture matérielle peut bloquer. Conserver
la dernière ligne visible et redémarrer manuellement en fastboot.

Si le test s’arrête avant « Group 0 », utiliser cette seconde image lors
d’un démarrage distinct. Elle conserve SQE et le diagnostic du routage,
sans écrire dans les registres CP ni préparer ZAP.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-sqe-v2.img
```

Photographier le bas de l’écran à partir de « SQE 206 ». La transcription
du précédent essai indiquait une restauration incomplète. Les nouveaux
résultats se lisent séparément.

| Ligne | Interprétation |
| --- | --- |
| CP bases and control restored | Les cinq registres testés sont revenus à zéro. |
| SID pair Ok | La paire de flux a passé les contrôles pendant la fenêtre de test. |
| Cleanup Restored | SMR0 est nul et les champs de destination initiaux sont rétablis. |
| Cleanup DetachedPending | SMR0 est nul mais la destination initiale n’a pas été rétablie. |
| Cleanup StillMatched | Le retrait n’est pas confirmé. Redémarrer sans autre opération. |
| Cleanup Untouched | Le test s’est arrêté avant de modifier le groupe. |

Même en cas de succès, la sonde laisse CB0 et les horloges configurées
jusqu’au redémarrage. La traduction effective par le GPU reste à tester.

Le test physique du 14 décembre a confirmé la restauration des registres CP,
le contrôle de la route active et le retrait du SMR. La destination S2CR
n’a pas retrouvé sa valeur initiale. La sonde suivante conserve donc le
routage tant que le GPU peut encore lire ses pages.

### Diagnostic des écritures Adreno v20

La photo v19 suggère CCU XOR nul et des pixels inchangés. Pour distinguer
une écriture parvenue au SMMU d’un compteur de travail interne, utiliser
le profil distinct suivant depuis le dossier nox.

```bash
./tools/build_submit.sh write
fastboot boot build-output/nox-boot-rpm-adreno-write-v20.img
```

La page de test dédiée à 0x40040000 est en lecture seule et non exécutable
pour le GPU. Ce démarrage cherche volontairement une faute de permission.
Le résultat et les marqueurs restent sur une autre page. La première faute
arrête la soumission sans reprise. Un blocage peut nécessiter un redémarrage
manuel. Relever les lignes depuis V20, y compris WPTR, FSR, FSYNR et Fault VA.

- ALIGNEDSTORE indique une faute d’écriture dans les 64 premiers octets
  d’une ligne de 256 octets. La requête a atteint la traduction mémoire.
- Après retraite du lot à 658, si les gardes restent intactes et qu’aucune
  faute ne remonte, le CP tente une écriture dans le remplissage à +0xfc0.
  CONTROLSTORE à 665 confirme que cette écriture témoin a été bloquée.
  Cela ne prouve pas que le moteur couleur utilise le même chemin.
- Sans faute classifiable, conserver les registres pour analyse. Aucun
  résultat de cette sonde ne valide le rendu des pixels.

### Topaz v34 — mélangeur RVB tactile

La v33 fonctionne sur le téléphone selon le retour utilisateur. La v34
reprend l’animation de démarrage, puis remplace le pavé tactile par
un mélangeur RVB pendant 60 secondes. Depuis `nox` :

```sh
./tools/test_adreno_submit.sh
./tools/build_submit.sh mixer
fastboot boot build-output/nox-boot-rpm-adreno-mixer-v34.img
```

Choisir le canal avec l’un des trois boutons colorés à gauche, puis
faire glisser le curseur central. Le premier doigt conserve la commande
jusqu’au relâchement. Toucher l’aperçu à droite rétablit `#40E0B0`.
Le réglage reste en RAM et ne modifie aucun paramètre du téléphone.

Le CPU trace le texte et les valeurs numériques. Le GPU écrit directement
les boutons, le curseur et l’aperçu dans la bande de 960 × 160 pixels
en (60, 1120). Le profil mixer ajoute les pages 1181 à 1349 du framebuffer
à partir de l’IOVA 0x40050000, avec des entrées invalides de part et d’autre.
Chaque rendu vérifie les 153 600 pixels et une marge de quatre pixels.
Le compteur final inclut le premier dessin. Pour confirmer le tactile,
observer les changements de couleur lors des gestes. Après le test,
redémarrer en fastboot. Aucun accès microSD nécessaire.

### Topaz v33 — pilotage tactile du logo A2D

La v32 a affiché les 192 images sur le téléphone en 6 400 ms avec 16 tours
de file et les trois pointeurs à 1926. Le profil `pad` poursuit après
cette animation et initialise le contrôleur FocalTech sur GENI SE2.

Depuis `nox`, sans flash, SIM ni microSD :

```sh
./tools/test_adreno_submit.sh
./tools/build_submit.sh pad
fastboot boot build-output/nox-boot-rpm-adreno-pad-v33.img
```

Dès `Touch anywhere for 45 s`, faire glisser un doigt horizontalement
sur tout l’écran. Le logo suit le doigt dans une zone de 496 × 96 pixels
du bandeau. La course verticale est limitée à 20 pixels. Poser un autre
doigt inverse les couleurs jusqu’à son retrait. Le suivi conserve
l’identifiant du premier doigt même si les contacts changent d’ordre.

Les poses identiques ne génèrent aucune commande. Les deux marqueurs de
fin, les pixels et la bordure sont vérifiés après chaque changement.
Aucune extension des pages GPU de la v31. La ligne de version descend
de huit pixels pour dégager la bordure. Un échec tactile ou graphique
arrête le test. Après 45 secondes, relever le nombre d’images validées,
les appuis et le pic de contacts. Sans contact le test reste non validé.
Redémarrer en fastboot après le test.

### Topaz v32 — animation A2D et réutilisation de la file

La v31 a affiché le logo directement sur le Topaz, avec les deux parités
vérifiées et RPTR, WPTR et shadow à 2064. La v32 reprend ce test puis
anime les trois lettres par décalage vertical pendant 192 images, retour
au repos inclus. Le CPU prépare les rectangles et lit les pixels. L’Adreno
écrit directement dans le framebuffer, sans extension des mappings v31.

Depuis `nox`, démarrage temporaire sans flash :

```sh
./tools/test_adreno_submit.sh
./tools/build_submit.sh motion
fastboot boot build-output/nox-boot-rpm-adreno-motion-v32.img
```

Chaque image occupe 642 mots, sans paquet coupé à la fin de la file de
8192 mots. Le CPU ne réutilise la zone source GMEM qu’après la fin du
test fixe. Une seule image est en vol. Le pointeur final et les deux
horodatages de la seconde passe sont contrôlés, puis les 30 720 pixels
et la bordure. Le test s’arrête à la première anomalie.

Attendu : `[DONE] V32 motion 192 verified wraps=16`, puis WPTR 1926.
La cadence est plafonnée à 30 images/s, soit au moins 6,4 secondes.
La durée inclut la vérification CPU et l’attente. Le test ne mesure pas
le débit maximal du GPU. Pas de synchronisation verticale ni de double
tampon. Redémarrer en fastboot après le test.

### Topaz v31 — logo A2D directement dans le framebuffer

La v30 a atteint WPTR 1422 sur le Topaz avec les trois contrôles de 512
pixels réussis. Son affichage passait encore par une copie CPU. Le profil
`present` conserve ces contrôles hors écran et désactive la copie des trois
lettres. Le CPU continue de tracer le fond et le journal.

Depuis `nox`, démarrage temporaire sans flash :

```sh
./tools/test_adreno_submit.sh
./tools/build_submit.sh present
fastboot boot build-output/nox-boot-rpm-adreno-present-v31.img
```

Le GPU voit uniquement les pages 177 à 278 du framebuffer à partir de
l’IOVA 0x40100000, en lecture/écriture et non exécutables. Les pages
adjacentes restent invalides. Ces 102 pages contiennent aussi des pixels
voisins. Le test vise le rectangle de 320 × 96 pixels en (704,168) et
contrôle une bordure de quatre pixels par lecture CPU.

Le pas physique de 4320 octets ne se représente pas en unités de 64.
Deux passes A2D de 23 rectangles utilisent chacune un pas de 8640 octets.
Après WPTR 1743, seules les lignes paires doivent avoir changé. Après
2064, les deux parités doivent former NOX, sans cadre blanc autour du N.
Chaque passe vérifie les deux horodatages et la page de résultat précédente.
Le message attendu est `[DONE] V31 GPU scanout 30720 pixels verified`.
En cas de `Screen(x,y,attendu,lu)`, les quatre valeurs sont hexadécimales.

Le DPU conserve la configuration du chargeur. Aucune synchronisation
verticale ni permutation de tampons. Redémarrer en fastboot après le test.

### Topaz v30 — rendu A2D en mémoire principale après ZAP et GMEM

Résultat physique v29 sur Topaz : PAS 13 a réussi les trois appels.
Le CP a atteint 1258 et les transferts GMEM ont passé les contrôles de
512 pixels. Le N provient du CP, le O et le X de GMEM. Le CPU agrandit
et copie les tuiles dans le framebuffer du chargeur.

La v30 reprend ces étapes, puis réutilise la même surface de 32 × 16 pixels
avec un pas de 128 octets. Aucun nouveau mapping GPU. Chaque soumission
attend les deux horodatages et vérifie le pointeur, les 512 pixels,
un échantillon CP, les gardes et la source. Les trois cibles sont :

- 1322 — remplissage uni de la moitié droite, O de gauche intact
- 1368 — copie texturée du N de 16 × 16 à gauche
- 1422 — deux rectangles à droite en mode de remplacement ONE/ZERO

En cas de succès, `[DONE] GMEM and A2D verified` apparaît. Le CPU recopie
N et O après vérification des trois étapes. Le logo reste donc visuellement
identique et le journal permet de distinguer le succès A2D du seul succès
GMEM. Pas de rendu 3D ni de présentation directe par le GPU.

Depuis le dossier `nox` :

```sh
./tools/test_adreno_submit.sh
./tools/build_submit.sh zap
fastboot boot build-output/nox-boot-rpm-adreno-zap-v30.img
```

Démarrage temporaire expérimental. Redémarrer en fastboot après le test.

### Topaz v29 — firmware signé A610 et transfert GMEM

La v28 s’est arrêtée à WPTR 323 avec `DTB region=0`, avant PAS. Le DTB
Android peut nommer le GPU `qcom,kgsl-3d0@5900000`. La v29 accepte ce nom
en plus de `gpu@5900000` et exige pour KGSL que le phandle de la réservation
corresponde à `zap-shader/memory-region`. Les cinq DTB avec KGSL extraits
du vendor_boot local de crDroid Topaz passent ce contrôle sur PC. Le DTB
sans GPU reste refusé.

La v29 valide le DTB avant les votes RPM. En cas d’échec, les informations
restent à l’écran. Le champ flags vaut 7 quand les deux nombres de cellules
valent 2 et que ranges est vide. En cas de succès, la séquence de la v28
continue après l’affichage du N.


Sur le téléphone, la v27 a mesuré 68 écritures GBIF pour le remplissage CP,
7 pour la référence, 7 pour CLEAR/STORE et 7 pour LOAD/STORE. Les 512 mots
restent à `0xa55ac33c` malgré les compteurs CCU et les barrières terminées.
La v28 teste si la transition vers le mode normal change ce résultat.

Pour relancer l’image v29 archivée depuis `nox`, sans carte microSD ni SIM :

```sh
fastboot boot build-output/nox-boot-rpm-adreno-zap-v29.img
```

Cette variante expérimentale appelle TrustZone et peut se bloquer. Démarrage
temporaire uniquement. Redémarrer en fastboot après le test. La v27 reste
disponible séparément et n’embarque pas ZAP.

Avant toute initialisation GPU, le DTB doit confirmer une réservation GPU
`no-map` à `0x55b15000` de 8 Kio. Une adresse nulle dans le journal indique
une réservation absente ou non reconnue. La variante à `0x55615000` est refusée.
Les appels PAS 13 utilisent SMC64 standard, avec reprise via x6. Après INIT_IMAGE
et MEM_SETUP, NOX copie les 2 096 octets du segment signé et complète uniquement
la première page de 4 Kio avec des zéros. AUTH_AND_RESET doit ensuite réussir.
Chaque appel exige SCM=0 et PAS=0. Aucun accès direct au registre de confiance.

Le CP doit rester au repos à 323 avant et après PAS. NOX publie ensuite
CP_SET_SECURE_MODE(0) et WHERE_AM_I jusqu’à 328. Le message
`V29 ZAP GMEM RESOLVE` confirme la consommation de ces commandes.
Les étapes suivantes finissent à 888, 942, 996, 1050 et 1258. Seule la
vérification des pixels et des gardes autorise l’affichage de O puis X
par copie CPU. Aucun shader 3D utilisateur n’est lancé.

### Topaz v27 — trafic GBIF pendant les transferts GMEM

La v24 atteint 849 avec les marqueurs attendus et des écritures couleur
comptées. La page conserve les valeurs initiales côté CP et CPU. La v25
atteint 399 avec les deux marqueurs à 399, 64 lectures et 64 écritures
GMEM comptées, mais zéro pixel conforme sur 512. La destination initiale
était nulle. Ce résultat ne distingue pas une écriture de zéros d’une
absence d’écriture.

La v26 retrouve les 512 témoins intacts après CLEAR/STORE à 935
et LOAD/STORE à 989. Les deux marqueurs avancent et CP et CPU relisent
0xa55ac33c. Les compteurs GMEM ne suffisent donc pas à valider la sortie.

Depuis le dossier `nox`, compiler puis démarrer sans flash.

```bash
./tools/build_submit.sh resolve
fastboot boot build-output/nox-boot-rpm-adreno-resolve-v27.img
```

Le N reste le témoin CP à 323. La v27 réutilise la zone de 32 × 16 pixels
à 0x40020700 (pas de 128 octets). La source à 0x40017000 occupe 2 Kio
de la dernière page du ring en lecture seule, au-delà de tout WPTR publié.
Chaque pixel source contient son index.

| WPTR | Contrôle | Échantillon attendu |
|---|---|---|
| 883 | Le CP initialise 512 témoins et lit le pixel source 66 | 0xff40425a en source, 0xa55ac33c en destination |
| 937 | Référence sans événement de dessin ni transfert de pixels | 0xa55ac33c |
| 991 | CLEAR puis STORE du fond uni | 0xff182034 |
| 1045 | LOAD du motif puis STORE vers la même destination | 0xff40425a |
| 1253 | Rectangles O et X puis STORE | 0xff62d6ff |

Après chaque STORE, relever les lignes STORE BASE, RESOLVE WPTR et CP.
Les deux marqueurs doivent égaler WPTR. SEED et ZERO comptent les témoins
restants et les mots nuls. MATCH compare les 512 pixels. Seul un fond
entièrement correct ou un témoin intégralement intact, y compris côté CP,
permet le test LOAD. Le second cas reste un échec du remplissage.
La copie doit réussir pour lancer O et X. Les contrôles incluent les
registres de transfert, le N et les gardes des deux pages. Seul un rendu
final vérifié est copié à l’écran par le CPU. Aucune microSD requise.

Les lots 937, 991 et 1045 ont chacun 54 mots et les mêmes écritures
de diagnostic. La référence utilise des NOP à la place des événements
de dessin et transfert. Le premier MATCH=512/512 à 937 confirme
simplement que les témoins sont intacts.

Les lignes GBIF donnent les variations de compteurs AXI0/AXI1 en battements
de bus, toutes sources GPU confondues. Les événements 34/35 et 46/47
proviennent de KGSL [a6xx_reg.h](https://github.com/LineageOS/android_kernel_qcom_sm8250/blob/lineage-20/drivers/gpu/msm/a6xx_reg.h#L876-L880).
Les sélecteurs occupent un octet chacun selon
[adreno_perfcounter.c](https://github.com/LineageOS/android_kernel_qcom_sm8250/blob/lineage-20/drivers/gpu/msm/adreno_perfcounter.c#L616-L643).
La sonde laisse les compteurs actifs jusqu’au redémarrage. Elle ne modifie
pas les sélecteurs si un compteur de trafic est déjà actif.

Photographier depuis GBIF AXI COUNTERS jusqu’à l’arrêt. GBIF MINUS REF
additionne les deux ports et soustrait la référence. Le résumé requiert
plus d’écritures à 883 qu’à 937. Un excès en lecture sur LOAD est compatible
avec une lecture de la source. Un excès en écriture ne prouve ni l’adresse
ni le contenu des données. Les scores mémoire restent décisifs.

### Premier envoi de commandes Adreno

Depuis le dossier `nox`, construire avec `./tools/build_submit.sh` puis
démarrer sans flash.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-submit-v24.img
```

Sur le téléphone, la v3 a confirmé ME_INIT et WHERE_AM_I au premier
contrôle, avec RPTR, WPTR et SHADOW à 12. GFSR était nul et FSR valait
0x400 (format seul). La valeur résiduelle de FSYNR ne signale donc
aucune nouvelle faute.

La v4 répète ce premier envoi puis contrôle les 1 024 mots de la page
de résultat. Si seul le premier mot a changé comme prévu, elle publie
les écritures CP_MEM_WRITE de seize lignes, un marqueur de fin puis
WHERE_AM_I. Les flux 0 et 1 restent raccordés à CB0 jusqu’au redémarrage.
La sonde peut bloquer. Revenir manuellement en fastboot après le relevé.

Photographier depuis « CP shadow confirmed » jusqu’aux dernières lignes.
En cas de blocage, conserver la dernière adresse affichée. Attendre
« CP tile 256 pixels verified » et RPTR, WPTR et SHADOW à 323. Un N
encadré de blanc apparaît en haut à droite uniquement si tous les pixels,
les zones de garde et le marqueur sont corrects. Le CPU fournit les couleurs
et agrandit la copie relue. Le GPU écrit le motif hors écran, sans accès
au framebuffer. Ce test n’utilise ni ZAP, ni shaders, ni rastérisation.

Sur le Topaz, le N de la v4 est apparu avec les trois pointeurs à 323,
les 256 pixels vérifiés et les zones de garde intactes. La v5 a atteint
360 pour les trois pointeurs et validé le marqueur de vidage, puis lu
zéro au mot 512 au lieu de 0xff29172b. Les autres pixels restent inconnus.

La v6 prépare aussi les modes d’adressage des blocs graphiques et les
registres PC, VFD et RB. Le N reste visible après un échec A2D. Photographier
les motifs en haut à droite et les dernières lignes du journal.

La v6 a atteint 379 avec le marqueur attendu et les 256 pixels à zéro.
La v7 commence par écrire puis vérifier 256 fois 0xa55ac33c à la destination
exacte du remplissage. Elle ajoute les invalidations de cache, le mode
BLIT2DSCALE, un événement DEBUG_LABEL par rectangle et une attente avant
le vidage couleur. Le N reste le témoin du premier transfert.

Sur le téléphone, la v7 a mesuré 256 pixels RB et retrouvé les 256
témoins intacts malgré le marqueur couleur à 651. La v8 initialise aussi
quatre registres UCHE avant le démarrage du SQE. Elle demande un vidage
UCHE après le vidage couleur et vérifie séparément les deux marqueurs.

Sur Topaz, la v8 s’est arrêtée avant le SQE au mot 0xe19. La v9
conserve l’écriture 0x81 et accepte pour ce seul registre la relecture
0x01 observée sur la photo ou 0x81. Vérifier la ligne UCHE CLIENT PF.
Les deux marqueurs restent à tester sur le téléphone.

Sur la photo de la v9, les deux marqueurs valent 658. Le CCU indique
64 demandes de lecture et 64 d’écriture, le RB compte 256 pixels et les
256 témoins restent intacts. Le compteur GMEM seul ne localise pas les données.

La v10 programme les plages UCHE et GMEM de l’A610 avant de raccorder
les flux. Après le premier remplissage, CP_REG_TO_MEM copie six registres
dans les mots 416 à 421. Relever A2D INFO, BASE, PITCH, TL et BR.
On attend 0x30, 0x0/0x40020800, 1 (64 octets), 0 et 0xf000f.
Une différence peut aussi provenir du mécanisme de relecture.
Si la sonde bloque plus tôt, photographier la dernière ligne visible.

Sur la photo de la v10, les six registres ont les valeurs attendues,
les deux marqueurs valent 666 et les 256 témoins sont intacts.
La v11 compare trois opérations dans le même lot. Les compteurs matériels
couvrent donc l’ensemble du lot. Photographier les lignes BLT, PIXEL,
CLEAR RGBA, SOLID, COPY, BLEND et les marqueurs.

- SOLID compare 64 pixels de couleur uniforme aux mots 768 à 831.
- COPY compare 64 pixels aux quatre premières lignes du N aux mots 832 à 895.
- BLEND compare les 256 pixels du carré sombre. Le mélange utilise les
  facteurs un pour la source et zéro pour la destination.

Les mots 422 à 427 conservent les contrôles du bloc RB et les composantes
de la couleur. Même un succès partiel reste visible dans les compteurs
de correspondance. Les trois résultats doivent être exacts avant le O.

Sur la photo de la v11, les trois scores sont nuls à 722. Les témoins
du carré sont intacts et les deux premiers pixels des bandes valent zéro.
La v12 ajoute un carré vert de 16 × 16 dans une page dédiée alignée à
4 Kio, au pas de 256 octets. Les 48 mots de garde de chaque ligne doivent
rester nuls. ALIGNED attend 256 correspondances et GUARDS attend zéro.

La v13 publie un premier WHERE_AM_I après les deux vidages et la capture des registres.
Elle affiche les scores CPU et vérifie les gardes avant que le processeur
de commandes recopie six mots. Les valeurs CP CONTROLS attendues sont
0xffffffff et 0x4e4f5802. Si elles correspondent, comparer CP ALIGNED,
SOLID, COPY et BLEND aux premiers pixels lus par le CPU. Ces échantillons
sont pris entre les deux séries de relectures CPU. Un écart peut aussi dépendre du délai.
Les quatre surfaces, les témoins et les zones de garde sont contrôlés
avant de poursuivre.

Sur Topaz, la v13 atteint 781 avec les témoins CP corrects et les quatre
premiers pixels inchangés. Le CPU retrouve également les 256 valeurs témoins.
La v14 teste le bit OVERWRITEEN dans GRAS et RB, en gardant les mêmes lots.
Le registre BLT final attendu vaut 0xf03088. Le résumé compare les lectures
des bandes et du carré. ALIGNED reste contrôlé séparément.

Sur Topaz, la v14 confirme BLT=0xf03088 mais les quatre surfaces restent
inchangées. La v15 teste COLOR_CACHE_SIZE=EIGHTH dans RB_CCU_CNTL à
offset couleur identique. Elle relève les compteurs avant les six copies CP
à la limite 741. UCHE TP indique les requêtes texture et les transferts lus
sur le bus. RAM WR compte les requêtes internes UCHE et ne prouve pas une
écriture en mémoire système. Ignorer ces compteurs si leur configuration
affiche WARN. Les relevés TSENS avant et après sont en dixièmes de degré.

Sur la v15, 640 pixels traités et 16 requêtes TP sont visibles, mais les
quatre surfaces conservent leurs données initiales. La v16 compare trois
opérations CP_BLIT. ALIGNED utilise FILL, COPY utilise COPY et les surfaces
SOLID et BLEND conservent SCALE. Les deux nouveaux paquets portent chacun
quatre mots supplémentaires de coordonnées. Une réussite partielle reste
un arrêt de diagnostic avant O et X.

La v16 a expiré à RPTR 716, WPTR 749, SHADOW 585. Le mot 716
correspond à WAIT_FOR_IDLE juste après le dernier SCALE. La v17 sépare les
quatre opérations par des vidages couleur et UCHE suivis de WHERE_AM_I.
Chaque étape mesure ses propres compteurs. Le premier écart de garde ou
de marqueur arrête les envois. Les scores de pixels sont diagnostiques
jusqu’au contrôle complet des deux pages.

La v17 expire au premier FILL avec WPTR 662 et SHADOW 585, sans pixel
compté. COPY n’a pas été soumis. La v18 conserve les vidages séparés et
utilise SCALE pour les quatre opérations. Après le mélange, vérifier les
registres CCU CTRL (0x08600001) et SP OUTPUT (0xf180) aux mots 428 et 429.
Un écart de relecture bloque les lots suivants.

Sur la v18, les quatre opérations terminent sans modification des pixels.
La photo suggère une relecture CCU de 0x08600000 et SP de 0xf180.
La v19 demande 0x08600000, garde la comparaison stricte du mot entier
et affiche CCU XOR pour distinguer les bits divergents. Elle teste aussi
le marqueur RM6_DIRECT_RENDER à la place de RM6_BLIT2DSCALE. Si les pixels
changent, il faudra distinguer les effets des deux changements.

La v20 a donné CONTROLSTORE à 0x40040fc0 après la retraite à 658.
La protection a détecté le témoin CP. Aucun défaut sur les pixels actifs
n’a été observé. La v21 rétablit la page en lecture et écriture et programme
BUFFERS_IN_SYSMEM dans GRAS_SC_BIN_CNTL et RB_CNTL. Les deux valeurs sont
relues aux mots 430 et 431. LOCATION GRAS=3 RB=3 confirme la configuration.
Seuls les scores mémoire et les gardes permettent de valider le rendu.
Le profil write reste celui de la v20.

Sur la v21, GRAS et RB relisent 3 et les quatre surfaces restent inchangées.
Sur Topaz, la v22 a validé les quatre premières écritures puis s’est arrêtée
avant le SQE. RBBM NC (0x534) a renvoyé 0xDEAFBEAD avant et après écriture.
La v23 laisse ce registre intact et reprend les quatre autres réglages de Linux
(ubwc_config.c et a6xx_set_ubwc_config) avant routage et démarrage du SQE.
NOX vérifie chaque écriture dans l’ordre RB, TPL1, SP, UCHE.
La v23 confirme [b, b, b, a00000] mais les pixels restent inchangés à 849.

La v24 ajoute UCHE_UNKNOWN_0E12 du profil Mesa A610. NC FINAL attend
[b, b, b, a00000, 10000000]. Une lecture initiale 0xDEAFBEAD arrête
le test avant écriture du registre concerné. Sur les surfaces linéaires,
tester les caches FULL avec la couleur après 8 Kio de profondeur
(CCU CTRL 0x01000000) et OVERWRITEEN désactivé (BLT 0xf03080).
Ces changements sont groupés. Une réussite demandera de les isoler.
RB SRC et COLOR comptent les transactions source et les écritures couleur.
Les deux compteurs de blocage CCU et A2D mesurent des cycles.
Les compteurs seuls ne valident jamais les pixels.
Si le démarrage se bloque plus tôt, relever la dernière ligne GPU visible.
Le profil de faute volontaire v20 conserve son initialisation précédente.

| Pointeur attendu | Contrôle de la v24 |
|---|---|
| 323 | N obtenu par transfert de valeurs explicites |
| 585 | Surface témoin vérifiée en mémoire |
| 662 | SCALE aligné, contrôle des gardes |
| 697 | SCALE sur la bande unie |
| 737 | SCALE texture sur la seconde bande |
| 809 | SCALE avec mélange et capture des registres |
| 849 | Six lectures CP puis vérification des deux pages |
| 892 | O carré obtenu par deux rectangles imbriqués |
| 1078 | X formé de douze blocs de 2 × 2 pixels après effacement |

Photographier depuis « V24 SYSMEM SCALE » ou depuis « UCHE setup »
si l’arrêt survient plus tôt. Les lignes CCU indiquent les cycles actifs,
les blocs couleur, les écritures GMEM et les demandes de lecture et
d’écriture 2D. Les deux valeurs de FENCES doivent égaler le pointeur
attendu à chaque étape A2D sauf au relevé intermédiaire à 809, où les deux marqueurs du lot portent déjà la valeur 849. La ligne RB donne les variations
des compteurs de cycles 2D, pixels valides et transactions en entrée et
en sortie. Les interpréter avec prudence, surtout en cas de WARN.
Au premier remplissage, SEED=256 indique que la surface relue conserve
toutes les valeurs témoins. SEED=0 avec NONZERO=0 indique que les 256
valeurs ont été remplacées par zéro. En cas d’écart, NONZERO indique combien des 256 pixels sont non nuls,
MATCH combien sont exacts et FENCE la valeur du marqueur. La sonde
effectue au plus 100 relectures par étape sans republier les commandes.

Les lots de dessin à 662, 697, 737, 809, 892 et 1078 utilisent CP_BLIT. Les remplissages utilisent
des coordonnées et une couleur. La copie utilise le N comme texture. La console agrandit
la surface relue uniquement après vérification de toute la page. Pour le
diagnostic, le mot 384 reçoit la confirmation de vidage du cache couleur,
le mot 400 celle du cache UCHE et les mots 512 à 767 contiennent les pixels A2D. Un arrêt après le N peut
donc être localisé avec la dernière ligne A2D, les trois pointeurs, IRQ,
GFSR et FSR. Aucun accès direct du GPU au framebuffer.

La v1 a lu zéro sur le mot 0x8c2 avant d’écrire le second seuil. La v2
configure aussi GBIF puis écrit les deux seuils à la suite. Photographier
les lignes ROQ et la fin du journal. Les valeurs attendues sont
`TWO=0x800060 ONE=0x40201b16`.

Sur Topaz, le démarrage suivant a atteint le lancement du SQE. La faute
à 0x40030000 correspond à la première page du firmware, avant publication
du pointeur d’écriture. La v3 autorise la lecture d’instructions GPU sur
les huit pages SQE en lecture seule. La file et le résultat restent
non exécutables. Vérifier les lignes « SQE RX » et « L3 first ».
Si la faute revient, relever « Fault VA », « TF », « CPU L3 slot »
et les registres bruts. TF et AFF avec PF à zéro ne permettent pas
d’attribuer la faute avec certitude aux permissions d’exécution.

Conserver le profil strict pour ce test. Si la v24 atteint le vingtième
contrôle avec TWO nul et ONE exact, une
variante expérimentale permet de tester cette hypothèse sur un démarrage
distinct. Construire avec `./tools/build_submit.sh roq` depuis `nox`.

```bash
fastboot boot build-output/nox-boot-rpm-adreno-roq-v23.img
```

Cette variante peut démarrer le SQE avec une taille de file non confirmée.
Elle peut figer le téléphone. Elle exige vingt lectures identiques de la
paire `0/0x40201b16` pour poursuivre avec l’avertissement. En cas d’autre
arrêt de la v24, conserver le relevé pour diagnostic.

Une autre variante indépendante, `NOX_SCM_PROBE=1 ./build.sh sm6225 release`,
interroge uniquement les capacités TrustZone nécessaires au futur chemin Adreno.
Elle vérifie la convention SMC64, la disponibilité des commandes PAS
d'authentification/reset et de support, la disponibilité de la commande
d'aperture SMMU GPU, puis le support du PAS GPU 13 si cette requête existe. Elle
n'exécute aucune de ces commandes mutantes : aucune initialisation PAS,
préparation mémoire, authentification, reset ou modification d'aperture. Cinq
requêtes distinctes au maximum, chacune bornée à quatre tentatives en cas de
retour « interrupted », puis arrêt avant DPU/tactile/microSD. Cinq tests hôtes
couvrent les encodages. L'image release `build-output/nox-boot-scm-query-readonly-v1.img`
est archivée avec le SHA-256 `ac8c435287ef83e20f733431d9e5b9a0b4b85f5ea1459c697aa943e0951c40b5`.
L'essai physique du 8 décembre 2026 a confirmé SMC64 et la disponibilité des
requêtes PAS auth/reset, PAS support et aperture SMMU GPU. La requête de support
du PAS GPU 13 a cependant renvoyé zéro ; aucune commande mutante n'a suivi. Ce
résultat isolé ne signifie pas que le zap Adreno est impossible : ni le chargeur
Adreno de Linux ni le chemin Topaz de MeowOS, consultés en lecture seule,
n'utilisent `PAS_IS_SUPPORTED` comme condition du chargement zap. MeowOS décrit
au contraire PIL init/memory setup/auth-reset avec PAS 13. Cette référence ne
prouve pas leur exécution sous Nox : aucun firmware n'a été chargé ou authentifié
ici et la sonde reste strictement non mutante. Elle ne produit aucun rendu Adreno.

Le plan ZAP décrit les trois appels PAS. Seul le profil distinct `zap`
(v28) les exécute. La sonde de capacités reste en lecture seule. La v28
corrige aussi le codage des appels standard SMC64 (bit 30) dans les deux
profils. Les résultats historiques de la sonde v1 concernent son ancien
encodage pour les requêtes après la détection initiale.

Le parser MDT a également été revérifié contre le vrai firmware : seuls les
`PT_LOAD` peuvent maintenant produire un segment externe. Les en-têtes ELF/hash
sont refusés par `segment_source` et passent exclusivement par `packed_metadata`,
au lieu d'être confondus avec `.b00/.b01`. Le vrai `.b00` (148 octets) et `.b01`
(6 712 octets) correspondent exactement aux métadonnées MDT, `.b02` contient le
seul segment de 2 096 octets à `0x55b15000`, et le SQE réel reste accepté en
version `0x206`. Huit tests MDT couvrent désormais cette séparation.

Les essais précédents ont aussi rencontré le timeout CMD8 SDHCI intermittent,
puis réussi après un nouveau `fastboot boot`. Un boot suivant avec le kernel de
récupération SDHCI a abouti sans timeout : la reprise CMD8 elle-même et le repli
après une erreur DMA0 n'ont donc pas été exercés physiquement.

Démonter la carte avant de la retirer :

```bash
sync
sudo umount /mnt/nox-root
```

## Chemin de démarrage

```text
fastboot boot nox-boot.img
  -> transition EL2 -> EL1
  -> initialisation du heap physique
  -> SDHCI à 0x04784000
  -> lecture du MBR et découverte de la partition Linux
  -> montage ext4 en lecture seule
  -> lecture et parsing de /sbin/init
  -> création des mappings utilisateur et de la pile EL0
  -> activation de la MMU et eret vers 0x400000
  -> SVC write/yield vers la console framebuffer
```

## SDHCI sur Topaz

Le DTB `sm6225-xiaomi-topaz.dtb` confirme :

```text
mmc@4784000
compatible = "qcom,sm6225-sdhci", "qcom,sdhci-msm-v5"
reg = <0x0 0x04784000 0x0 0x1000>
```

Le driver actuel effectue CMD0/CMD8/ACMD41/CMD2/CMD3/CMD7/CMD16 puis CMD17 en
PIO, un secteur de 512 octets à la fois. Il gère l'adressage SDHC/SDXC par
secteur. Les écritures, le DMA et les interruptions ne sont pas implémentés.

Le driver conserve les broches SDC2 dédiées telles que l'ABL les a configurées,
comme le pilote pinctrl SM6115 d'U-Boot qui ignore explicitement ces broches
spéciales. Il configure la détection active-haut GPIO88 dans TLMM EAST (mesurée
à 1 carte insérée), puis reproduit la
séquence U-Boot connue pour fonctionner sur ce téléphone : reset BCR de SDCC2,
vote GPLL0, cœur RCG à 200 MHz, diviseur SDHCI 3.0 pour obtenir environ 392,6 kHz,
reset/mise hors tension du DLL et délai de 1 ms après chaque commande. Les
registres vendor `0x20c`/`0x21c` sont programmés selon la version du cœur lue à
`0x318`. La console affiche ces états, la valeur SDC2 avant/après le reset et la
commande SDHCI fautive en cas d'échec. Le timing legacy et les statuts de
commande/donnée sont initialisés avant CMD0 ; les erreurs ne sont plus effacées
avant leur lecture. Après un timeout ou une erreur de commande, les circuits CMD
puis DAT sont réinitialisés séparément, comme dans les références U-Boot/Linux
consultées en lecture seule. L'identification rejoue CMD0/CMD8 au maximum trois
fois, avec 10 ms entre les tentatives, et exige la réponse CMD8 `0x1aa`. Cette
reprise bornée vise le timeout CMD8 intermittent observé physiquement ; son
efficacité sur ce cas reste à confirmer sur le téléphone. Ce port suit U-Boot,
et non le chemin d'horloge directe de Linux. La conservation des broches SDC2 a
permis le démarrage microSD physique confirmé par l'utilisateur.

Tous les polls utilisent le compteur physique ARM64 (`CNTPCT_EL0`) et non un
nombre d'itérations : 100 ms pour le reset, les clocks et les inhibitions de
commande, 1 s pour les réponses, la disponibilité de la carte et les lectures.
Ainsi, l'optimisation release ne raccourcit plus les délais matériels. Les
diagnostics distinguent reset, inhibition, ACMD41, réponse de commande, FIFO et
fin de transfert.

Les régulateurs L22A/L5A/L7A restent sous contrôle RPM et doivent encore être
programmés par Nox pour un démarrage à froid autonome ; cette étape suppose que
le bootloader les a laissés actifs. Bien que le pilote U-Boot demande VMMC/VQMMC,
cette version de son arbre n'a pas de driver RPM PM6125 lié : la présence de ces
lignes dans son code ne prouve pas qu'il change réellement ces alimentations.
Leur prise en charge explicite ne doit pas être confondue avec l'activation du
signal `POWER_CONTROL` du contrôleur.

## ext4 supporté

- blocs de 1, 2 ou 4 Kio, avec géométrie du superbloc et compteurs de groupes
  validés ; chaque inode et chaque bloc lu est borné au filesystem ;
- descripteurs de groupe de 32 ou 64 octets ;
- extents, y compris les index vers des feuilles, les trous et les extents
  `unwritten` lus comme des zéros, avec un décodeur borné testé sur hôte ;
- blocs directs, simple/double/triple indirection pour les anciens fichiers ;
- répertoires et fichiers jusqu'à 16 Mio dans ce loader initial ;
- lecture seule, sans replay du journal ni vérification des checksums.

Des tests hôte injectent un lecteur de secteurs en RAM dans le driver réel et
valident le chemin `/sbin/init` à travers deux répertoires, leurs inodes, des
fichiers sparse en feuille simple ou sous un index à deux feuilles, ainsi que
les erreurs de type, de chemin et d'inode hors limites. Les répertoires vides,
non alignés sur la taille de bloc ou contenant un enregistrement tronqué sont
rejetés.

Un second test, ignoré par défaut, ouvre une partition ext4 démontée avec
`File::open` en lecture seule et compare chaque octet du vrai `/sbin/init` au
binaire release. Il faut fournir explicitement `NOX_TEST_EXT4_DEVICE` (la
partition ext4, pas le disque entier) et `NOX_EXPECT_INIT`, puis le lancer avec
`--ignored`. La commande complète figure dans `README.md`. La suite normale
n'accède jamais à la carte physique.

## Diagnostic visuel

Les carrés en haut de l'écran restent visibles au-dessus de la console :

| Carré Rust | Signification |
| --- | --- |
| 0 blanc | entrée Rust atteinte |
| 1 vert / rouge | succès / échec SDHCI |
| 2 vert / rouge | succès / échec du montage ext4 |
| 3 vert / rouge | succès / échec du chargement de `/sbin/init` |
| 4 cyan | tentative de passage en EL0 |
| 4 vert | premier SVC reçu depuis EL0 : init s'exécute |
| 4 rouge | échec de création du processus |
| 5 cyan | initialisation GENI/TLMM et identification tactile en cours |
| 5 vert | chip ID FocalTech lu avec succès |
| 5 rouge | tactile indisponible ; le démarrage continue sans lui |

La console affiche également le détail de l'erreur (`NoCard`, `Timeout`,
`NoPartition`, `InvalidMagic`, `NotFound`, etc.). Un carré cyan seul ne prouve
pas que PID 1 tourne ; le vert et les messages `NOX-INIT` confirment le SVC.

## Tactile FocalTech

Avant SDHCI, le kernel configure GENI I2C SE2 à `0x04a88000`, vote ses clocks,
active AVDD (GPIO36), pulse RESET (GPIO86), puis lit le registre chip ID `0xa3`
à l'adresse I2C `0x38`. Un échec est non fatal et apparaît comme `[WARN] Touch
unavailable` ; le démarrage SD/EL0 continue.

Le syscall 5 conserve l'interface simple : un contact dans `x1`/`x2`, zéro sans
contact, `-ENODEV` si le contrôleur n'a pas répondu, ou `-EIO` après une erreur
de transfert. Le syscall 6 prend en `x0` un tampon EL0 et en `x1` sa taille,
exactement 248 octets, à une adresse alignée sur 8 octets. Le tampon contient
31 mots `u64` : nombre de contacts,
puis `x`, `y` et identifiant FocalTech pour chacun des dix slots. La valeur de
retour est le nombre de contacts actifs ou la même erreur négative.

L'interface compte les appuis et les glissements, conserve une trace après le
relâchement et affiche jusqu'à dix contacts avec leurs identifiants et
coordonnées. Un appui immobile ouvre une carte, Back revient à l'accueil et un
glissement vertical défile sans recouvrir l'en-tête. Le doigt principal est suivi
par tracking ID : le multipoint, un relâchement partiel ou une erreur I²C ne doit
pas produire de faux appui. Les dix slots sont lus à chaque rapport ; les slots
relâchés/vides ne ressuscitent jamais d'anciennes coordonnées. Le simple contact,
deux contacts simultanés avec IDs distincts, les gestes et la navigation ont été
confirmés physiquement sur le shell par défaut. À cause de l'ancien bug de feature,
ces validations ne s'appliquent pas au vrai shell compositeur VIG0+DMA0.

Ce pilote suppose que l'ABL a chargé le firmware GENI I2C. Le mode
`sm6225_gfxtest` n'accède pas au matériel : il injecte deux contacts fictifs,
teste leur glissement et leur relâchement, ouvre System, revient avec Back puis
fait défiler l'accueil jusqu'aux cartes Radios et Sensors.
