# Fontes e ícones do aplicativo

Tudo aqui é embutido em `fetchrush-app`. O egui lê TTF e OTF, não WOFF2.

| Arquivo | Origem e versão | Licença | Como foi feito |
|---|---|---|---|
| `fonts/BigShouldersDisplay-ExtraBold.ttf`, `-ext.ttf` | npm `@fontsource/big-shoulders-display` 5.3.1, peso 800, recortes `latin` e `latin-ext` | OFL-1.1, `OFL-big-shoulders-display.txt` | WOFF2 para TTF, tabelas sem alteração |
| `fonts/IBMPlexMono-Regular.ttf`, `-Medium.ttf` e os `-ext.ttf` | npm `@fontsource/ibm-plex-mono` 5.3.2, pesos 400 e 500, recortes `latin` e `latin-ext` | OFL-1.1, `OFL-ibm-plex-mono.txt` | WOFF2 para TTF, tabelas sem alteração |
| `fonts/IBMPlexSans-Regular.ttf`, `-SemiBold.ttf` | IBM Plex Sans 3.005, TTF completo (latim, grego e cirílico), copiado de `assets/fonts/ibm-plex-sans` do editor Zed | OFL-1.1, `OFL-ibm-plex-sans.txt` | cópia sem alteração |
| `icons/Phosphor.ttf` | Phosphor Icons 2.1, regular, da crate `egui-phosphor` 0.15.0 | MIT, `LICENSE-phosphor.txt` | cópia sem alteração |

Escrita que nenhuma delas tem (japonês, árabe) sai com a fonte do sistema.

## Refazer

A conversão foi feita uma vez, com o CoreText do macOS, e o resultado está no repositório. Para uma fonte nova, qualquer decodificador de WOFF2 serve, como o `woff2_decompress` do Google; depois, atualize as somas abaixo.

## SHA-256

```
b0593ba6d674696f47d96f0dca83a12747d7bcfc5c8b579fe3bccb1fdb550195  fonts/BigShouldersDisplay-ExtraBold-ext.ttf
06d50ebd43bd417630b1aea1c918b291616727d77900f147f78d41f0649d8522  fonts/BigShouldersDisplay-ExtraBold.ttf
29bfe31113c428699e051b6ec563606d24de505503f06f41c0fc9108ea7aed97  fonts/IBMPlexMono-Medium-ext.ttf
21f6bd3c89554f78b331f8ef4e0ce3f9194ef9fac81d6271ccc6ec5cd6972016  fonts/IBMPlexMono-Medium.ttf
9347de2d7c389a94d73d8f55d5efeb0421f334b7134fab5cab989f5b0a42faf0  fonts/IBMPlexMono-Regular-ext.ttf
0990afc752d6fb57875ca191b135d94e17798bece149d3ae901c84b52b697adc  fonts/IBMPlexMono-Regular.ttf
975dcda37d80f038dcd143c22e33ca2d97a0cc5a929aace1c749153b0fe1afa5  fonts/IBMPlexSans-Regular.ttf
a20caf8286023a6a7a85e40b1d2a4ae9fc3e3b1f9eda8f4c542dd4986af67bb1  fonts/IBMPlexSans-SemiBold.ttf
06b91e022b7ee899a63efced879392a74f0bacbda54e4467e9f663220d173a10  icons/Phosphor.ttf
```

Origem das conversões:

```
088f423f09136bc96b5a7cc7232d671a1ad06a5ff1cf90cd1e24a8d9809d471c  big-shoulders-display-latin-800-normal.woff2
8b17f670d85945c981898a93860de2a2ed4c1b12d6f036e7fbd0ee6154ca6288  big-shoulders-display-latin-ext-800-normal.woff2
7ced53420784c93cecccb7c27237594f0e41e5a7990581565f0aef8eda9e9d2f  ibm-plex-mono-latin-400-normal.woff2
7ba7a2b0f611cda114878d9412ed356481ee5232c7b188ac2fad4d01dd6c4263  ibm-plex-mono-latin-ext-400-normal.woff2
6e618344335cc436ffd25deba4f4cb5a60ca6c3a4832e67f236ca43922f74eea  ibm-plex-mono-latin-500-normal.woff2
18f641271b1393a07e1cc09e3528b1abcf4eb7294b454c8a3561d1455abb12c6  ibm-plex-mono-latin-ext-500-normal.woff2
```
