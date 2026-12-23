#!/bin/sh
# Mede 1 contra 8 conexões e grava o traço de um download real, que o site reproduz.
# Sai com erro se 8 conexões não forem pelo menos 4 vezes mais rápidas que 1.
#
#   sh bin/medir.sh    grava docs/evidencias/medicoes.json e traco.json
set -eu
cd "$(dirname "$0")/.."
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"

# Neste Mac, compilar e medir esperam a vez entre os times.
vez=""
if [ -f ../programa/bin/vez ]; then vez="python3 ../programa/bin/vez pesado 3"; fi

$vez cargo build --release --locked -p puxa-cli -p puxa-falhas
exec $vez python3 - <<'PY'
import datetime
import hashlib
import json
import os
import platform
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ARQUIVO = "ubuntu-26.04-desktop-arm64.iso"
MIB = 32
TAXA_KIB = 1024
VEZES_MINIMO = 4
PRAZO = 180

binarios = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release"


def servir():
    """O servidor de falhas na primeira porta livre: a 4269, da demonstração, ou uma dos testes."""
    for porta in range(4269, 4260, -1):
        servidor = subprocess.Popen(
            [binarios / "puxa-falhas", "--porta", str(porta), "--nome", ARQUIVO,
             "--tamanho", str(MIB), "--taxa", str(TAXA_KIB)],
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        endereco = servidor.stdout.readline().split()
        if endereco:
            return servidor, endereco[1], servidor.stdout.readline().split()[1]
        servidor.wait()
    sys.exit("nenhuma porta livre entre 4261 e 4269")


def baixar(url, pasta, conexoes, sha):
    """Devolve os segundos do processo inteiro e um quadro por linha que ele escreveu."""
    comando = [binarios / "puxa", "baixar", url, "-o", pasta / f"destino-{conexoes}",
               "--conexoes", str(conexoes), "--json"]
    ambiente = {**os.environ, "PUXA_DIR": str(pasta / f"dados-{conexoes}")}
    quadros = []
    comeco = time.monotonic()
    with subprocess.Popen(comando, env=ambiente, stdout=subprocess.PIPE, text=True) as puxa:
        vigia = threading.Timer(PRAZO, puxa.kill)
        vigia.start()
        try:
            for linha in puxa.stdout:
                download = json.loads(linha)
                if download["trechos"]:
                    quadros.append({"ms": round((time.monotonic() - comeco) * 1000),
                                    "baixados": download["baixados"], "trechos": download["trechos"]})
            codigo = puxa.wait()
        finally:
            vigia.cancel()
            puxa.kill()
    segundos = time.monotonic() - comeco
    if codigo != 0:
        sys.exit(f"o puxa saiu com código {codigo} com {conexoes} conexões")
    baixado = (pasta / f"destino-{conexoes}" / ARQUIVO).read_bytes()
    if hashlib.sha256(baixado).hexdigest() != sha:
        sys.exit(f"SHA-256 diferente com {conexoes} conexões")
    return segundos, quadros


def gravar(nome, dados, **formato):
    destino = Path("docs/evidencias") / nome
    destino.parent.mkdir(parents=True, exist_ok=True)
    destino.write_text(json.dumps(dados, ensure_ascii=False, **formato) + "\n")


# Morto por fora, o `finally` ainda encerra o servidor e apaga a pasta.
signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
pasta = Path(tempfile.mkdtemp(prefix="puxa-", dir="/private/tmp" if os.path.isdir("/private/tmp") else None))
servidor = None
try:
    servidor, url, sha = servir()
    uma, _ = baixar(url, pasta, 1, sha)
    oito, quadros = baixar(url, pasta, 8, sha)
finally:
    if servidor:
        servidor.kill()
        servidor.wait()
    shutil.rmtree(pasta)

total = MIB * 1024 * 1024
if not quadros or quadros[-1]["baixados"] != total:
    sys.exit("o traço não chegou ao fim do arquivo")

vezes = uma / oito
gravar("medicoes.json", {
    "data": datetime.date.today().isoformat(),
    "maquina": f"{platform.system()} {platform.machine()}",
    "condicao": "servidor de falhas do projeto em 127.0.0.1, limitado a 1 MiB/s por conexão; "
                "tempo do processo `puxa baixar` inteiro, compilado em release. Em um site de verdade, "
                "o ganho depende de o servidor limitar cada conexão.",
    "arquivo_mib": MIB,
    "taxa_por_conexao_kib_s": TAXA_KIB,
    "segundos_1_conexao": round(uma, 2),
    "segundos_8_conexoes": round(oito, 2),
    "vezes_mais_rapido": round(vezes, 2),
    "sha256_igual": True,
}, indent=2)
gravar("traco.json", {"arquivo": ARQUIVO, "total": total, "conexoes": 8, "quadros": quadros},
       separators=(",", ":"))

print(f"1 conexão: {uma:.2f} s   8 conexões: {oito:.2f} s   {vezes:.2f} vezes mais rápido")
if vezes < VEZES_MINIMO:
    sys.exit(f"8 conexões deviam ser pelo menos {VEZES_MINIMO} vezes mais rápidas que 1")
PY
