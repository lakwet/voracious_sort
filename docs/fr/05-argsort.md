# Argsort (expérimental)

Les indices qui mettent les clés dans l'ordre, sans toucher aux clés : ce
dont un dataframe ou une base de données a besoin pour réordonner d'autres
colonnes de la même façon. Feature [`argsort`](06-features.md#argsort) ; son
API va changer (voir plus bas).

## `voracious_argsort`

```rust
pub fn voracious_argsort(bytes: &[u8]) -> Vec<u32>   // feature argsort
```

*Depuis la 2.1.6, expérimental.* Les indices de clés de 16 octets (colonnes
GUID / UUID, le `FixedSizeBinary(16)` d'Arrow), les clés à la suite dans
`bytes`, comparées comme des octets (`memcmp`). Les clés égales peuvent
sortir dans n'importe quel ordre.

**Arguments.** `bytes` : les clés, un multiple de 16 octets, au plus
`u32::MAX` clés.

**Résultat.** Les indices (`u32`) des clés dans l'ordre croissant.

```rust
use voracious_radix_sort::voracious_argsort;

let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(keys.as_flattened()), vec![1, 2, 0]);
```

## Ce qui arrive

La prochaine version de l'argsort apporte tous les types de clés primitifs,
des clés d'octets de toute largeur (plusieurs colonnes d'un coup, encodées en
une clé par ligne), un second argument (les indices à trier), des options
(ordre décroissant, valeurs nulles, place des NaN, limite), des indices
`u32` ou `u64` selon la taille du tableau, et un ordre stable garanti.
