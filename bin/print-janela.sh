#!/bin/sh
# Abre a janela do Puxa com downloads locais andando e grava o que ela desenhou. Não captura a tela.
# Uso: python3 ../programa/bin/vez tela 1 sh bin/print-janela.sh [imagem.png]
set -eu

cd "$(dirname "$0")/.."
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --quiet --locked --bin puxa --bin puxa-app --bin puxa-falhas
binarios="${CARGO_TARGET_DIR:-target}/debug"
imagem="${1:-docs/evidencias/design/app-janela-real.png}"

pasta=$(mktemp -d /private/tmp/puxa-XXXXXX)
abertos=""
limpar() {
    for pid in $abertos; do kill "$pid" 2>/dev/null || true; done
    for pid in $abertos; do wait "$pid" 2>/dev/null || true; done
    rm -rf "$pasta"
}
trap limpar EXIT
trap 'exit 1' INT TERM

export PUXA_DIR="$pasta/dados"
mkdir "$pasta/Downloads"

# Cada endereço é um servidor, e cada servidor precisa estar de pé antes do download.
servir() {
    porta=$1
    nome=$2
    shift 2
    "$binarios/puxa-falhas" --porta "$porta" --nome "$nome" "$@" > "$pasta/$porta.txt" 2>&1 &
    servidor=$!
    abertos="$abertos $servidor"
    espera=100
    # O endereço só é escrito depois de a porta abrir: uma resposta na porta pode ser de outro programa.
    until grep -q "/$nome" "$pasta/$porta.txt"; do
        espera=$((espera - 1))
        if [ "$espera" -eq 0 ] || ! kill -0 "$servidor" 2>/dev/null; then
            cat "$pasta/$porta.txt" >&2
            echo "o servidor da porta $porta não subiu" >&2
            exit 1
        fi
        sleep 0.1
    done
}

servir 4266 inkscape-1.5.dmg --tamanho 12
servir 4267 ubuntu-26.04-desktop-arm64.iso --tamanho 96 --taxa 1400
servir 4268 blender-5.0-linux-x64.tar.xz --tamanho 48 --taxa 500
servir 4269 acervo-de-mapas-1970.zip --tamanho 24 --taxa 900 --ignora-range

"$binarios/puxa" baixar "http://127.0.0.1:4266/inkscape-1.5.dmg" -o "$pasta/Downloads" > /dev/null
"$binarios/puxa" adicionar -o "$pasta/Downloads" \
    "http://127.0.0.1:4267/ubuntu-26.04-desktop-arm64.iso" \
    "http://127.0.0.1:4268/blender-5.0-linux-x64.tar.xz" \
    "http://127.0.0.1:4269/acervo-de-mapas-1970.zip" > /dev/null

rm -f "$imagem"
"$binarios/puxa-app" --print "$imagem" &
janela=$!
abertos="$abertos $janela"
restam=300
while kill -0 "$janela" 2>/dev/null; do
    restam=$((restam - 1))
    [ "$restam" -gt 0 ] || { echo "a janela passou de 30 s aberta" >&2; exit 1; }
    sleep 0.1
done
wait "$janela"
[ -s "$imagem" ] || { echo "a imagem da janela saiu vazia" >&2; exit 1; }
echo "gravada: $imagem"
