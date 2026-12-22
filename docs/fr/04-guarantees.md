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
| `voracious_sort`, `voracious_stable_sort`, `voracious_mt_sort` | oui : les éléments égaux sont identiques bit à bit, aucun ordre entre eux ne peut se voir |
| `voracious_sort_by_key` | **oui, garanti** |
| `voracious_sort_unstable_by_key` | **non** |
| `voracious_argsort` (expérimental) | pas encore garanti |

## Mémoire et pile

Certaines voies utilisent un tampon aussi grand que le tableau ou que sa
moitié, alloué et libéré à chaque appel : prévoyez un tampon aussi grand que
le tableau. Les petits tableaux et beaucoup de grands sont triés sur place.
Un tri strictement sur place est prévu.

Certaines voies utilisent la pile : jusqu'à environ 260 Kio pour des
tableaux `u16` / `i16` de 65 536 clés ou plus, au plus environ 50 Kio pour
des clés de 32 bits, 60 Kio pour des entiers de 64 bits et 80 Kio pour des
`f64`, à toute taille ; environ 14 Kio par octet de clé pour le tri
instable par clé d'enregistrements de 64 octets ou plus (environ 300 Kio
avec des clés de 128 bits, 120 Kio avec des clés de 64 bits). Les piles par
défaut (1 Mio pour le thread principal sous Windows, 2 Mio pour les threads
de Rust, rayon ou tokio, 8 Mio sous Linux et macOS) suffisent ; un thread
créé avec une pile plus petite peut ne pas suffire.

## Plateformes

Du Rust pur. Les voies SIMD (NEON sur ARM, AVX2 et BMI2 sur x86) sont
choisies à l'exécution : une compilation générique tourne partout et utilise
ce que le processeur a. Testé sur x86-64 (Linux, Windows) et ARM64 (Windows,
macOS).

## Version minimale de Rust

Rust 1.88.
