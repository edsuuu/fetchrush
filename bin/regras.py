#!/usr/bin/env python3
"""Tira cada regra I1 a I9 (docs/arquitetura.md) do código, numa cópia, e confere que o teste falha.

python3 ../programa/bin/vez pesado 3 python3 bin/regras.py

Grava docs/evidencias/regras.json e sai com erro se alguma regra saiu sem nenhum teste reclamar.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
MOTOR = "crates/motor/src/"

# (regra, o que sai do código, [(arquivo, trecho, substituto)], [alvo do cargo test, filtro])
RETIRADAS = [
    ("I1", "o diário passa a anotar o que a rede entregou, e não o que foi escrito",
     [("dominio/trechos.rs", "|&Trecho { inicio, posicao, fim, .. }| Faixa { inicio, posicao, fim }",
       "|&Trecho { inicio, recebido, fim, .. }| Faixa { inicio, posicao: recebido, fim }")],
     ["--lib", "diario_garante_so_o_que_foi_escrito"]),
    ("I2", "os pedidos de trecho deixam de levar If-Range",
     [("sonda.rs", "if let Some(validador) = validador {", "if let Some(validador) = validador.filter(|_| false) {")],
     ["--test=propriedades", "regra_i2"]),
    ("I2", "ETag fraco passa a valer para trechos",
     [("dominio/validador.rs", "etag.starts_with('\"') && ", "")],
     ["--test=propriedades", "regra_i2"]),
    ("I3", "o início do 206 deixa de ser conferido",
     [("dominio/validador.rs", "if intervalo.inicio != inicio {", "if intervalo.inicio != inicio && false {")],
     ["--test=integridade", "criterio_06b_content_range_com_inicio_errado"]),
    ("I3", "o que passa do fim do trecho deixa de ser descartado",
     [("trecho.rs", "dados.truncate(cabem);", "let _ = cabem;")],
     ["--test=integridade", "criterio_06c"]),
    ("I4", "o nome final é dado por rename, que sobrescreve",
     [("escritor.rs", "match fs::hard_link(parcial, destino) {", "match fs::rename(parcial, destino) {")],
     ["--lib", "nome_final_ocupado_no_ultimo_instante"]),
    ("I4", "o nome é dado por rename e sem olhar o que já está na pasta",
     [("escritor.rs", "match fs::hard_link(parcial, destino) {", "match fs::rename(parcial, destino) {"),
      ("escritor.rs", "!existe(&pasta.join(nome)) && ", "")],
     ["--test=propriedades", "regra_i4"]),
    ("I5", "o validador do 206 deixa de ser comparado",
     [("dominio/validador.rs", "!self.confere(cabecalhos) || ", "")],
     ["--test=integridade", "criterio_05"]),
    ("I5", "nem o 206 nem a retomada comparam o validador",
     [("dominio/validador.rs", "!self.confere(cabecalhos) || ", ""),
      ("download.rs", "visto == total && *dele == validador", "visto > 0 || total == 0 || *dele == validador")],
     ["--test=propriedades", "regra_i5"]),
    ("I6", "a trava ocupada deixa de barrar a segunda instância",
     [("servico.rs", "Err(TryLockError::WouldBlock) => Err(Erro::Ocupado),",
       "Err(TryLockError::WouldBlock) => Ok(arquivo),")],
     ["--test=propriedades", "regra_i6"]),
    ("I7", "o corte de um trecho deixa um byte em dois trechos",
     [("dominio/trechos.rs", "std::mem::replace(&mut self.trechos[indice].fim, inicio);",
       "std::mem::replace(&mut self.trechos[indice].fim, inicio + 1);")],
     ["--lib", "regra_i7"]),
    ("I8", "cada trecho pede o endereço original e segue o redirecionamento",
     [("download.rs", "self.preparar(url_final, nome, total, validador)",
       "self.preparar(self.pedido.url.clone(), nome, total, validador)"),
      ("trecho.rs", "rede.pedir(&rede.direto, &alvo.url, pedido)", "rede.pedir(&rede.segue, &alvo.url, pedido)")],
     ["--test=propriedades", "regra_i8"]),
    ("I9", "a espera por um bloco perde o prazo de silêncio",
     [("trecho.rs", "timeout(silencio, resposta.chunk())", "timeout(silencio * 1000, resposta.chunk())")],
     ["--test=propriedades", "regra_i9_servidor_sem_saida"]),
    ("I9", "falhas seguidas sem progresso deixam de ter teto",
     [("dominio/estado.rs", "(self.sem_progresso < tempos.falhas_sem_progresso).then_some(", "Some(")],
     ["--test=propriedades", "regra_i9_servidor_sem_saida"]),
    ("I9", "o fluxo único perde o teto de reinícios",
     [("download.rs", "espera.filter(|_| reinicios < self.rede.tempos.reinicios) else", "espera else")],
     ["--test=propriedades", "regra_i9_fluxo_unico"]),
]


def testar(copia, alvo):
    # Sem incremental: o rustc 1.97.1 cai ao reaproveitar o que compilou antes de o motor mudar.
    ambiente = {"CARGO_BUILD_JOBS": "2", **os.environ, "CARGO_TARGET_DIR": str(copia / "target"), "CARGO_INCREMENTAL": "0"}
    comando = ["cargo", "test", "-p", "puxa-motor", *alvo]
    fim = subprocess.run(comando, cwd=copia, env=ambiente, capture_output=True, text=True, timeout=900)
    saida = fim.stdout + fim.stderr
    if "could not compile" in saida:
        sys.exit(f"não compilou ({' '.join(alvo)}):\n{saida[-4000:]}")
    passaram = sum(int(quantos) for quantos in re.findall(r"(\d+) passed", saida))
    falharam = re.findall(r"^test (\S+).* \.\.\. FAILED$", saida, re.MULTILINE)
    return fim.returncode, passaram, falharam


def main():
    base = "/private/tmp" if Path("/private/tmp").is_dir() else None
    pasta = Path(tempfile.mkdtemp(prefix="puxa-", dir=base))
    try:
        copia = pasta / "copia"
        shutil.copytree(RAIZ, copia, ignore=shutil.ignore_patterns("target", ".git"))

        # Sem retirar nada, todos os testes da lista passam: a falha que vier depois é da retirada.
        for alvo in sorted({tuple(alvo) for *_, alvo in RETIRADAS}):
            codigo, passaram, falharam = testar(copia, alvo)
            if codigo != 0 or passaram == 0:
                sys.exit(f"sem retirar nada, {alvo} não passou: {falharam or 'nenhum teste rodou'}")

        registro = []
        for regra, retirada, trocas, alvo in RETIRADAS:
            originais = {}
            for arquivo, trecho, substituto in trocas:
                caminho = copia / MOTOR / arquivo
                texto = caminho.read_text()
                originais.setdefault(caminho, texto)
                if texto.count(trecho) != 1:
                    sys.exit(f"{regra}: o trecho a retirar de {arquivo} mudou; atualize bin/regras.py")
                caminho.write_text(texto.replace(trecho, substituto))
            _, _, falharam = testar(copia, alvo)
            for caminho, texto in originais.items():
                caminho.write_text(texto)
            registro.append({"regra": regra, "retirada": retirada, "testes_que_falharam": falharam})
            print(f"{regra}  {'pego ' if falharam else 'PASSOU'}  {retirada}: {', '.join(falharam)}", flush=True)

        destino = RAIZ / "docs/evidencias/regras.json"
        destino.parent.mkdir(parents=True, exist_ok=True)
        destino.write_text(json.dumps(registro, ensure_ascii=False, indent=2) + "\n")
        soltas = [uma["regra"] for uma in registro if not uma["testes_que_falharam"]]
        if soltas:
            sys.exit(f"nenhum teste reclamou da retirada de: {', '.join(soltas)}")
    finally:
        shutil.rmtree(pasta)


if __name__ == "__main__":
    main()
