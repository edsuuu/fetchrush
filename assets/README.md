# Fontes e ícones do aplicativo

Tudo aqui é embutido em `fetchrush-app`. O egui lê TTF e OTF, não WOFF2.

| Arquivo | Origem e versão | Licença | Como foi feito |
|---|---|---|---|
| `fonts/Kanit-BoldItalic.ttf`, `-ExtraBoldItalic.ttf` e os `-ext.ttf` | npm `@fontsource/kanit` 6.0.0, pesos 700 e 800 itálico, recortes `latin` e `latin-ext`: os mesmos WOFF2 de `site/fonts/` | OFL-1.1, `OFL-kanit.txt` | WOFF2 para TTF, tabelas sem alteração |
| `fonts/IBMPlexSans-Regular.ttf`, `-SemiBold.ttf` | IBM Plex Sans 3.005, TTF completo (latim, grego e cirílico), copiado de `assets/fonts/ibm-plex-sans` do editor Zed | OFL-1.1, `OFL-ibm-plex-sans.txt` | cópia sem alteração |
| `icons/Phosphor.ttf` | Phosphor Icons 2.1, regular, da crate `egui-phosphor` 0.15.0 | MIT, `LICENSE-phosphor.txt` | cópia sem alteração |

Escrita que nenhuma delas tem (japonês, árabe) sai com a fonte do sistema.

## Refazer

A conversão foi feita uma vez, com o CoreText do macOS, e o resultado está no repositório. Para uma fonte nova, qualquer decodificador de WOFF2 serve, como o `woff2_decompress` do Google; depois, atualize as somas abaixo.

## SHA-256

```
495de5f949139551793a329eb3d5ef9114b4d36163e4ec9150cf3dda5eb141c0  fonts/Kanit-BoldItalic-ext.ttf
fcf10b527dcbd35a57eff336ae3dcc650894c8061aea665d243354a32474800a  fonts/Kanit-BoldItalic.ttf
436aa35a2d4ee575ca19e8385dcfd536230dd2d45447091a3e1fd0c0c6aa9368  fonts/Kanit-ExtraBoldItalic-ext.ttf
b2758f2245175123c764efe9b35e5c2f0a838b0b17ef37d96bec1b97091452d1  fonts/Kanit-ExtraBoldItalic.ttf
975dcda37d80f038dcd143c22e33ca2d97a0cc5a929aace1c749153b0fe1afa5  fonts/IBMPlexSans-Regular.ttf
a20caf8286023a6a7a85e40b1d2a4ae9fc3e3b1f9eda8f4c542dd4986af67bb1  fonts/IBMPlexSans-SemiBold.ttf
06b91e022b7ee899a63efced879392a74f0bacbda54e4467e9f663220d173a10  icons/Phosphor.ttf
```

As somas dos WOFF2 de origem estão em `docs/decisions.md`.
