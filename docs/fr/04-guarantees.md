# Garanties

## Ordre des flottants

Les flottants sont rangés dans l'ordre de
[`f64::total_cmp`](https://doc.rust-lang.org/std/primitive.f64.html#method.total_cmp) :
les NaN négatifs d'abord, puis les valeurs négatives, -0.0, +0.0, les
valeurs positives, les NaN positifs. Chaque valeur revient avec ses bits
intacts (charge utile des NaN, signe de zéro).

## Stabilité

Un tri est stable quand les éléments égaux gardent leur ordre d'entrée.

| Tri | Stable |
|---|---|
| `voracious().sort()`, `voracious_mt().sort()` (et les anciennes `voracious_sort`, `voracious_stable_sort`, `voracious_mt_sort`) | oui : les éléments égaux sont identiques bit à bit, aucun ordre entre eux ne peut se voir |
| `voracious().stable().sort_by_key(key)`, `voracious_mt().sort_by_key(key)` (et l'ancienne `voracious_sort_by_key`) | **oui, garanti** |
| `voracious().sort_by_key(key)` sans `stable()`, `voracious().in_place().sort_by_key(key)` (et l'ancienne `voracious_sort_unstable_by_key`) | **non** |
| `voracious_argsort` (expérimental) | pas encore garanti |

## Mémoire et pile

Certaines voies utilisent un tampon aussi grand que le tableau ou que sa
moitié, alloué et libéré à chaque appel : prévoyez un tampon aussi grand que
le tableau. Les petits tableaux et beaucoup de grands sont triés sur place.
`voracious().in_place()` trie sans aucun tampon (en développement : plus
lent pour l'instant).

Certaines voies utilisent la pile : jusqu'à environ 260 Kio pour des
tableaux `u16` / `i16` de 65 536 clés ou plus, au plus environ 50 Kio pour
des clés de 32 bits, 60 Kio pour des entiers de 64 bits et 80 Kio pour des
`f64`, à toute taille ; environ 14 Kio par octet de clé pour le tri
instable par clé d'enregistrements de 64 octets ou plus (environ 300 Kio
avec des clés de 128 bits, 120 Kio avec des clés de 64 bits). Les piles par
défaut (1 Mio pour le thread principal sous Windows, 2 Mio pour les threads
de Rust, rayon ou tokio, 8 Mio sous Linux et macOS) suffisent ; un thread
créé avec une pile plus petite peut ne pas suffire.

Le tri multithread ([`voracious_mt`](02-sorts.md#voracious_mt)) utilise plus
de pile, sur le thread appelant et sur ceux du pool : prévoyez 512 Kio par
thread (testé sur des clés de 8 à 64 octets construites pour le faire
descendre le plus profond possible ; 128 Kio ne suffisent pas).

## Mémoire du tri multithread

**En bref.** En plus de la slice, le tri prend :

- en mode mémoire basse (`low_memory(true)`) : une quantité fixe, de
  l'ordre de 8 Mio par thread, quelle que soit la slice (sauf pour des clés
  de peu de valeurs possibles, comptées : jusqu'à 1/64 des clés est alors
  mis de côté) ;
- par défaut : la même chose, plus une part de la slice qui dépend du
  nombre de threads : threads / 256 sur des clés réparties régulièrement
  (3 % à 8 threads, 6 % à 16).

Exemple : 4 Go de `u32` (un milliard de clés) sur 16 threads. Mémoire
basse : 90 Mo de plus, mesurés. Défaut : 350 Mo de plus, et un tri 2 à 15 %
plus rapide selon les clés. Sous environ 1 Go de clés régulières, les deux
modes prennent la même mémoire. Le détail :

[`voracious_mt`](02-sorts.md#voracious_mt) alloue, à côté de la slice et le
temps de l'appel, deux choses par thread :

- **des cases** : 257, de 4 Kio (16 Kio à partir d'environ 100 millions de
  clés) : 1 à 4 Mio par thread ;
- **un tampon**, aussi grand que le plus grand groupe de clés que le thread
  trie à part. Sur des clés réparties régulièrement, un groupe est un 256e
  de la slice.

Ce qui change entre les deux modes, c'est le tampon :

| Mode | Tampon d'un thread | Mémoire à côté de la slice, environ |
|---|---|---|
| `low_memory(false)` (défaut) | le groupe : slice / 256 sur clés régulières | threads × (4 Mio + slice / 256) |
| `low_memory(true)` | 4 Mio au plus | threads × 8 Mio au plus |

Exemples de calcul, 16 threads :

- 100 millions de `u32` (400 Mo) : un groupe fait 400 Mo / 256 = 1,5 Mio,
  sous le plafond : les deux modes prennent 16 × (4 + 1,5) = 88 Mio.
- Un milliard de `u32` (4 Go) : un groupe fait 15 Mio. Défaut : 16 ×
  (4 + 15) = 304 Mio. Mémoire basse : 16 × 8 = 128 Mio au plus.

Mesuré (Core Ultra 9 185H, 16 threads, pic alloué à côté de la slice, en
part de la slice) :

| Slice | Clés | Défaut | Mémoire basse |
|---|---|---|---|
| 100 millions de `u32` (400 Mo) | régulières | 26 % | 26 % |
| 300 millions de `u32` (1,2 Go) | régulières | 13 % | 7 % |
| un milliard de `u32` (4 Go) | régulières | 9 % (350 Mo) | 2 % (90 Mo) |
| 300 millions de `u64` (2,4 Go) | régulières | 10 % | 4 % |
| 100 millions de `u32` (400 Mo) | deux champs, 64 valeurs du premier | 94 % | 18 % |
| 300 millions de `u32` (1,2 Go) | deux champs, 64 valeurs du premier | 7 % | 7 % |
| un milliard de `u32` (4 Go) | deux champs, 64 valeurs du premier | 2 % | 2 % |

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

- **Le défaut** quand la vitesse passe d'abord. Sur des clés régulières,
  c'est le plus rapide des deux à partir de quelques centaines de millions
  de clés : le mode mémoire basse a été mesuré 6 à 19 % plus lent de 300
  millions à un milliard de clés.
- **`low_memory(true)`** quand la mémoire doit être connue d'avance (un
  serveur, beaucoup de tris à la fois, des slices de plusieurs Gio), ou
  quand les clés sont regroupées autour de peu de valeurs dans des slices
  de moins de 1 Gio : il y est aussi le plus rapide (20 à 35 % mesurés sur
  des clés à deux champs). Sous environ 250 Mio de clés, les deux modes
  sont le même tri (sauf pour les petites slices ci-dessus).

Les tris à un thread sont décrits plus haut
([Mémoire et pile](#mémoire-et-pile)).

## Plateformes

Du Rust pur. Les voies SIMD (NEON sur ARM, AVX2 et BMI2 sur x86) sont
choisies à l'exécution : une compilation générique tourne partout et utilise
ce que le processeur a. Testé sur x86-64 (Linux, Windows) et ARM64 (Windows,
macOS).

## Version minimale de Rust

Rust 1.89.
