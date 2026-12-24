// O que os dois testes da extensão dividem: a pasta temporária, o `puxa servir`, o `puxa-falhas`
// e os servidores de um caso só. Portas de 4261 a 4268, sempre em 127.0.0.1.
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as dormir } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

export const RAIZ = fileURLToPath(new URL('../..', import.meta.url));
const FAIXA = [4261, 4262, 4263, 4264, 4265, 4266, 4267, 4268];

export function temporario() {
    return mkdtempSync(join(process.platform === 'darwin' ? '/private/tmp' : tmpdir(), 'puxa-'));
}

function binario(nome) {
    const alvo = process.env.CARGO_TARGET_DIR ?? join(RAIZ, 'target');
    const caminho = join(alvo, 'debug', process.platform === 'win32' ? `${nome}.exe` : nome);
    if (!existsSync(caminho)) {
        execFileSync('cargo', ['build', '--locked', '-p', 'puxa-cli', '-p', 'puxa-falhas'], {
            cwd: RAIZ,
            stdio: 'inherit',
            env: { CARGO_BUILD_JOBS: '2', ...process.env },
        });
    }
    return caminho;
}

export async function esperar(oQue, condicao, prazo = 30_000) {
    const fim = Date.now() + prazo;
    for (;;) {
        const valor = await condicao();
        if (valor) return valor;
        if (Date.now() > fim) throw new Error(`passou do prazo: ${oQue}`);
        await dormir(20);
    }
}

/** Sobe um servidor do Node na primeira porta livre da faixa. */
export async function servidor(atender) {
    const http = createServer(atender);
    const prazo = Date.now() + 120_000;
    for (;;) {
        for (const porta of FAIXA) {
            http.listen(porta, '127.0.0.1');
            try {
                await once(http, 'listening');
                return {
                    porta,
                    url: (caminho) => `http://127.0.0.1:${porta}${caminho}`,
                    fechar: () => {
                        http.closeAllConnections();
                        http.close();
                    },
                };
            } catch (erro) {
                if (erro.code !== 'EADDRINUSE') throw erro;
            }
        }
        if (Date.now() > prazo) throw new Error(`nenhuma porta livre em ${FAIXA.join(', ')}`);
        await dormir(200);
    }
}

export async function portaLivre() {
    const ocupada = await servidor(() => {});
    ocupada.fechar();
    return ocupada.porta;
}

async function encerrar(processo) {
    if (processo.exitCode !== null || processo.signalCode !== null) return;
    const saiu = once(processo, 'exit');
    processo.kill('SIGINT');
    const teimoso = setTimeout(() => processo.kill('SIGKILL'), 5000);
    await saiu;
    clearTimeout(teimoso);
}

/** O `puxa servir` de verdade, com a pasta de dados e a de downloads dentro de `raiz`. */
export async function subirPuxa(raiz) {
    const dados = join(raiz, 'dados');
    const destino = join(raiz, 'destino');
    mkdirSync(dados);
    mkdirSync(destino);
    // Sem isto, a pasta padrão seria a de downloads de verdade.
    writeFileSync(join(dados, 'estado.json'), JSON.stringify({
        versao: 1,
        proximo_id: 1,
        downloads: [],
        filas: [{ nome: 'Principal', simultaneos: 3, ligada: true, agenda: null }],
        categorias: [],
        ajustes: { pasta_padrao: destino },
    }));
    const porta = await portaLivre();
    const processo = spawn(binario('puxa'), ['servir', '--porta', String(porta)], {
        env: { ...process.env, PUXA_DIR: dados },
        stdio: ['ignore', 'ignore', 'inherit'],
    });
    const parar = () => encerrar(processo);
    try {
        await esperar('a API do puxa servir', () => {
            if (processo.exitCode !== null) throw new Error('o puxa servir saiu antes da hora');
            return existsSync(join(dados, 'api.porta'));
        });
    } catch (erro) {
        await parar();
        throw erro;
    }
    const token = readFileSync(join(dados, 'api.token'), 'utf8');
    const lista = async () => {
        const resposta = await fetch(`http://127.0.0.1:${porta}/v1/downloads`, {
            headers: { Authorization: `Bearer ${token}` },
        });
        if (!resposta.ok) throw new Error(`a lista respondeu ${resposta.status}`);
        return resposta.json();
    };
    const acabar = (url) => esperar(`o fim de ${url}`, async () => (await lista()).find(
        (download) => download.url === url && ['concluido', 'erro'].includes(download.situacao.tipo),
    ));
    return { porta, token, destino, lista, acabar, parar };
}

/** O servidor de falhas do projeto, com um arquivo só. */
export async function subirFalhas(nome, mib, kibPorSegundo) {
    const porta = await portaLivre();
    const argumentos = ['--porta', porta, '--nome', nome, '--tamanho', mib, '--taxa', kibPorSegundo];
    const processo = spawn(binario('puxa-falhas'), argumentos.map(String), { stdio: ['ignore', 'pipe', 'inherit'] });
    let saida = '';
    processo.stdout.on('data', (parte) => (saida += parte));
    const parar = () => encerrar(processo);
    try {
        const sha = await esperar('o puxa-falhas', () => saida.match(/sha-256\s+([0-9a-f]{64})/)?.[1]);
        return { url: `http://127.0.0.1:${porta}/${nome}`, sha, tamanho: mib * 1024 * 1024, parar };
    } catch (erro) {
        await parar();
        throw erro;
    }
}
