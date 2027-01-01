# Argsort

L'ordre des clés, sans les déplacer : les indices dans lesquels les lire.

## Clés de 16 octets

```rust
use voracious_radix_sort::Voracious;

let cles: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(cles.voracious_arg().sort(), [1, 2, 0]);
```

**Ce que ça fait.** Rend les indices (`u32`) qui mettent dans l'ordre des clés
de 16 octets (colonnes d'UUID), comparées comme des octets ; les clés ne
bougent pas. Au plus `u32::MAX` clés. Les clés égales peuvent sortir dans
n'importe quel ordre. Feature [`argsort`](05-features.md#laquelle-choisir).

**Expérimental** : cette fonction va changer (tous les types de clés, des
options, un ordre stable).
