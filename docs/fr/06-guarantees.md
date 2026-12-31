# Garanties

Ce sur quoi vous pouvez compter, quelles que soient les données. Rien ici n'est nécessaire pour trier.

## Stabilité

Un tri est stable quand les éléments égaux gardent leur ordre d'entrée.

| Tri | Stable |
|---|---|
| `voracious().sort()`, `voracious_mt().sort()` | oui : les éléments égaux sont identiques bit à bit, aucun ordre entre eux ne peut se voir |
| `voracious().stable().sort_by_key(key)`, `voracious_mt().stable().sort_by_key(key)` | **oui, garanti** |
| `voracious().sort_by_key(key)`, `voracious_mt().sort_by_key(key)` : sans `stable()` ;  `voracious().in_place().sort_by_key(key)` | **non** |
| `voracious_arg().sort()` (expérimental) | pas encore garanti |

## Ordre des flottants

Les flottants sont rangés dans l'ordre de
[`f64::total_cmp`](https://doc.rust-lang.org/std/primitive.f64.html#method.total_cmp) :
les NaN négatifs d'abord, puis les valeurs négatives, -0.0, +0.0, les
valeurs positives, les NaN positifs. Chaque valeur revient avec ses bits
intacts (charge utile des NaN, signe de zéro).

## Mémoire et pile

Certaines voies utilisent un tampon aussi grand que le tableau ou que sa
moitié, alloué et libéré à chaque appel : prévoyez un tampon aussi grand que
le tableau. Les petits tableaux et beaucoup de grands sont triés sur place.
`voracious().in_place()` trie sans aucun tampon (en développement : plus
lent pour l'instant). Les tableaux de longueur fixe jusqu'à 16 octets, sauf de
4, 8 ou 16 (`[u8; 3]`, `[f32; 3]`...), prennent plus : 8 ou 16 octets à côté de
chacun.

Certaines voies utilisent la pile : jusqu'à environ 260 Kio pour des
tableaux `u16` / `i16` de 65 536 clés ou plus, au plus environ 50 Kio pour
des clés de 32 bits, 60 Kio pour des entiers de 64 bits et 80 Kio pour des
`f64`, à toute taille ; environ 14 Kio par octet de clé pour le tri
instable par clé d'enregistrements de 64 octets ou plus (environ 300 Kio
avec des clés de 128 bits, 120 Kio avec des clés de 64 bits). Les piles par
défaut (1 Mio pour le thread principal sous Windows, 2 Mio pour les threads
de Rust, rayon ou tokio, 8 Mio sous Linux et macOS) suffisent ; un thread
créé avec une pile plus petite peut ne pas suffire.

Le tri multithread ([`voracious_mt()`](03-multithread.md)) utilise plus
de pile, sur le thread appelant et sur ceux du pool : prévoyez 512 Kio par
thread (testé sur des clés de 8 à 64 octets construites pour le faire
descendre le plus profond possible ; 128 Kio ne suffisent pas).

## Mémoire du tri multithread

**En bref.** En plus de la slice, le tri prend :

- en mode mémoire basse (`low_memory(true)`) : 8 à 20 Mio par thread, 30 au
  plus, et 0,6 % de la slice, la liste de ses morceaux. Une partie des clés peut
  aussi être mise de côté : de clés presque triées, celles qui ne sont pas à leur
  place (jusqu'à 1/8 de la slice environ, 1/4 au pire) ; de clés de peu de
  valeurs possibles, comptées, celles qui sont loin des autres (jusqu'à 1/32) ;
  de clés répétées à la suite, la liste de ces suites (jusqu'à 1/8 pour des
  `u32`) ; d'un groupe de clés déjà en quelques suites triées, jusqu'à la
  moitié ;
- par défaut : davantage, une part de la slice qui dépend du nombre de
  threads : environ 5 % à 8 threads et 9 % à 16 pour des slices de 4 à 8 Go
  de clés réparties régulièrement, une part plus grande des slices plus
  petites, plus petite des plus grandes.

Exemple : 4 Go de `u32` (un milliard de clés) sur 16 threads d'un Ryzen 9
3950X. Mémoire basse : 140 Mo de plus. Défaut : 370 Mo de plus, et un tri 1,7
fois plus rapide. Jusqu'à 400 Mo environ, les deux modes prennent la même
mémoire. Sur 80 Go de `u64` (dix milliards de clés), le mode mémoire basse
prend 0,5 Go de plus, le mode par défaut 1,8 Go et 8 % de temps en moins. Le
détail :

[`voracious_mt()`](03-multithread.md) découpe d'abord les clés en groupes
de valeurs voisines, de 256 à 4096 : autant qu'il en faut pour qu'un groupe
tienne dans les caches d'un cœur (environ 2 Mo sur les processeurs mesurés).
Il alloue, à côté de la slice et le temps de l'appel, deux choses par thread :

- **des cases** : une par groupe, de 4 à 16 Kio : 1 à 4 Mio par thread avec
  256 groupes, 32 Mio avec 4096 (64 Mio là où une page de mémoire fait
  16 Kio, comme sur Apple Silicon) ;
- **un tampon**, aussi grand que le plus grand groupe que le thread trie à
  part.

Un thread qui redécoupe ensuite un grand groupe, seul, prend 4 Mio de cases au
moins, et 16 Mio pour un groupe de 16 Mio ou plus.

Le mode mémoire basse garde 256 groupes quelle que soit la slice, et plafonne
le tampon :

| Mode | Groupes | Tampon d'un thread | Mémoire à côté de la slice, environ |
|---|---|---|---|
| `low_memory(false)` (défaut) | 256 à 4096 | un groupe | threads × (cases + slice / groupes) |
| `low_memory(true)` | 256 | 4 Mio au plus | threads × 8 à 20 Mio, 30 au plus, + 0,6 % de la slice |

Sur un processeur Intel, les clés de 32 bits gardent 256 groupes par défaut
aussi : elles n'y gagnent rien à en avoir plus.

Exemples de calcul, 16 threads, clés régulières, sur un processeur dont chaque
cœur a 4 Mio du plus grand cache (Ryzen 9 3950X) :

- 100 millions de `u32` (400 Mo) : 256 groupes de 1,5 Mio. Les deux modes
  prennent 16 × (4 + 1,5) = 88 Mio.
- Un milliard de `u32` (4 Go) : 2048 groupes de 1,9 Mio, cases de 8 Kio.
  Défaut : 16 × (16 + 1,9) = 286 Mio, et les tampons plus petits du
  découpage.

Mesuré (Ryzen 9 3950X, 16 threads, pic alloué à côté de la slice, en part de
la slice ; à 8 threads, environ la moitié) :

| Slice | Clés | Défaut | Mémoire basse |
|---|---|---|---|
| 100 millions de `u32` (400 Mo) | régulières | 26 % | 26 % |
| 300 millions de `u32` (1,2 Go) | régulières | 15 % | 7 % |
| un milliard de `u32` (4 Go) | régulières | 9 % (370 Mo) | 4 % (140 Mo) |
| deux milliards de `u32` (8 Go) | régulières | 9 % (700 Mo) | 4 % (280 Mo) |
| 300 millions de `u64` (2,4 Go) | régulières | 15 % | 6 % |
| un milliard de `u64` (8 Go) | régulières | 9 % (700 Mo) | 4 % (280 Mo) |
| 67 millions de `u64` (0,5 Go) | 32 valeurs de l'octet du haut | 52 % (280 Mo) | 52 % (280 Mo) |

Sur des clés regroupées autour de quelques valeurs (un client ou une
catégorie dans les bits de tête), les groupes sont inégaux : par défaut,
dans une slice de moins d'environ 1 Gio, la mémoire à côté peut approcher
sa taille ; dans les slices plus grandes, le mode par défaut trie sur place
les groupes de plus de deux fois un groupe régulier, comme le mode mémoire
basse le fait pour tous, et ne prend pas plus que sur des clés régulières.

Petites slices de `u32`, `i32` et `f32`, sur un processeur x86-64 avec
AVX2 : par défaut, jusqu'à 2 Mio de clés, chaque thread trie un morceau de
la slice, et les morceaux sont fusionnés par des tampons de deux
fois la taille de la slice en tout. Le mode mémoire basse les trie sur place.

Lequel choisir :

- **Le défaut** quand la vitesse passe d'abord. À partir de quelques
  centaines de millions de clés, c'est le plus rapide des deux : le mode
  mémoire basse prend 1,3 à 1,4 fois son temps en médiane, jusqu'à 2,1 fois sur des `f64` en cloche (Ryzen 9 3950X, 16 threads, 268
  millions et un milliard de clés ; clés déjà triées ou de peu de valeurs
  différentes : le même temps).
- **`low_memory(true)`** quand la mémoire doit être connue d'avance (un
  serveur, beaucoup de tris à la fois, des slices de plusieurs Gio), ou
  quand les clés sont regroupées autour de peu de valeurs dans des slices
  de moins de 1 Gio : il y est aussi le plus rapide (20 à 35 % mesurés sur
  des clés à deux champs). Sous environ 250 Mio de clés, les deux modes
  sont le même tri (sauf pour les petites slices ci-dessus).

Les tris à un thread sont décrits plus haut
([Mémoire et pile](#mémoire-et-pile)).

## Règles pour la clé

La fonction de clé (un champ, une conversion, un calcul) est appelée plusieurs
fois par élément : gardez-la légère, rendez toujours la même clé pour le même
élément, et ne paniquez pas. Si vous sortez de ces règles, l'ordre n'est plus
garanti, mais la sûreté de la mémoire l'est toujours : une panique laisse la
slice avec tous ses éléments, dans un ordre quelconque, ou arrête le processus
si elle tombe pendant un déplacement d'éléments ; des clés qui changent
donnent un ordre non défini, une panique, ou un processus qui s'arrête avec un
message. Jamais de comportement indéfini.

## Clés très larges

Les tris par clé rangent chaque clé (moins la plus petite) avec sa position
dans 128 bits. Quand l'étendue des clés demande plus de 128 − log2(n) bits
(typiquement des `u128` / `i128` aléatoires : UUID, empreintes), la slice
est triée par le `sort_by_key` de la bibliothèque standard, à sa vitesse.
Les slices de `u128` / `i128` elles-mêmes (`voracious().sort()`) ne sont pas
concernées.

## Plateformes

Du Rust pur. Les voies SIMD (NEON sur ARM, AVX2 et BMI2 sur x86) sont
choisies à l'exécution : une compilation générique tourne partout et utilise
ce que le processeur a. Testé sur x86-64 (Linux, Windows) et ARM64 (Windows,
macOS).

## Version minimale de Rust

Rust 1.89.
