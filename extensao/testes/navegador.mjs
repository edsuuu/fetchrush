// Carrega `extensao/` no Chrome instalado, sem janela e em perfil temporário, pelo protocolo de
// depuração num cano. Nada toca o perfil nem a pasta de downloads de quem roda.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { existsSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as dormir } from 'node:timers/promises';
import { RAIZ, esperar, servidor, subirFalhas, subirPuxa, temporario } from './comum.mjs';

const CHROME = process.env.CHROME ?? {
    darwin: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    win32: 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
}[process.platform] ?? 'google-chrome';

class Navegador {
    constructor(perfil) {
        this.pendentes = new Map();
        this.ouvintes = [];
        this.downloads = [];
        this.ultimo = 0;
        this.processo = spawn(CHROME, [
            '--headless=new', '--remote-debugging-pipe', '--enable-unsafe-extension-debugging',
            `--user-data-dir=${perfil}`, '--no-first-run', '--no-default-browser-check', '--no-proxy-server',
            // Sem isto o Chrome pediria o chaveiro do sistema.
            '--use-mock-keychain', '--password-store=basic',
            '--disable-background-networking', '--disable-sync', '--disable-component-update',
        ], { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] });
        // Chrome que não abre ou que morre: quem espera resposta falha, e a limpeza roda.
        const morreu = (motivo) => this.pendentes.forEach(({ falhou }) => falhou(new Error(motivo)));
        this.processo.on('error', (erro) => morreu(`o Chrome não abriu: ${erro.message}`));
        this.processo.on('exit', () => morreu('o Chrome saiu'));
        this.processo.stdio[3].on('error', () => {});
        let resto = '';
        this.processo.stdio[4].setEncoding('utf8').on('data', (parte) => {
            const mensagens = (resto + parte).split('\0');
            resto = mensagens.pop();
            mensagens.forEach((mensagem) => this.receber(JSON.parse(mensagem)));
        });
    }

    receber({ id, method, params, result, error }) {
        if (id) {
            const { pronto, falhou } = this.pendentes.get(id);
            this.pendentes.delete(id);
            return error ? falhou(new Error(error.message)) : pronto(result);
        }
        if (method === 'Browser.downloadWillBegin') this.downloads.push({ ...params, state: 'inProgress' });
        if (method === 'Browser.downloadProgress') {
            const download = this.downloads.find(({ guid }) => guid === params.guid);
            if (download) download.state = params.state;
        }
    }

    pedir(method, params = {}, sessionId) {
        const id = ++this.ultimo;
        this.processo.stdio[3].write(`${JSON.stringify({ id, method, params, sessionId })}\0`);
        return new Promise((pronto, falhou) => {
            const prazo = setTimeout(() => falhou(new Error(`o Chrome não respondeu ${method}`)), 20_000);
            this.pendentes.set(id, {
                pronto: (valor) => (clearTimeout(prazo), pronto(valor)),
                falhou: (erro) => (clearTimeout(prazo), falhou(erro)),
            });
        });
    }

    /** Abre uma página da extensão e devolve quem avalia código dentro dela. */
    async abrir(url) {
        const { targetId } = await this.pedir('Target.createTarget', { url });
        const { sessionId } = await this.pedir('Target.attachToTarget', { targetId, flatten: true });
        const avaliar = async (expression) => {
            const { result, exceptionDetails } = await this.pedir(
                'Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId,
            );
            if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
            return result.value;
        };
        await esperar(`a página ${url}`, () => avaliar(
            `location.href === ${JSON.stringify(url)} && document.readyState === 'complete'`,
        ));
        return avaliar;
    }

    /** Abre o endereço, que o navegador baixa, e espera o download chegar a `estado`. */
    async baixar(url, estado) {
        const antes = this.downloads.length;
        await this.pedir('Target.createTarget', { url });
        return esperar(`o download de ${url} ficar ${estado}`, () => {
            const download = this.downloads[antes];
            if (!download || download.state === 'inProgress') return false;
            assert.equal(download.state, estado, `o navegador terminou o download de ${url} de outro jeito`);
            return download;
        }, 60_000);
    }

    async fechar() {
        if (!this.processo.pid || this.processo.exitCode !== null || this.processo.signalCode !== null) return;
        const saiu = once(this.processo, 'exit');
        const teimoso = setTimeout(() => this.processo.kill('SIGKILL'), 5000);
        await this.pedir('Browser.close').catch(() => this.processo.kill('SIGKILL'));
        await saiu;
        clearTimeout(teimoso);
    }
}

/** PIDs que ainda usam o perfil do teste. */
function doPerfil(perfil) {
    const processos = execFileSync('ps', ['-axo', 'pid=,command='], { encoding: 'utf8', maxBuffer: 1 << 26 });
    return processos.split('\n').filter((linha) => linha.includes(`--user-data-dir=${perfil}`))
        .map((linha) => Number(linha.trim().split(/\s+/)[0]));
}

/** Os auxiliares do Chrome saem um pouco depois do principal. */
async function conferirQueNaoSobrou(perfil) {
    if (process.platform === 'win32') return console.log('não conferido no Windows: processos que sobraram');
    try {
        await esperar('os processos do Chrome saírem', () => doPerfil(perfil).length === 0, 15_000);
    } catch (erro) {
        const sobras = doPerfil(perfil);
        sobras.forEach((pid) => process.kill(pid, 'SIGKILL'));
        throw new Error(`${erro.message}; sobraram ${sobras.length} processos do perfil de teste`);
    }
    console.log('ok - nenhum processo do perfil de teste ficou');
}

const sha = (caminho) => createHash('sha256').update(readFileSync(caminho)).digest('hex');

const raiz = temporario();
const perfil = join(raiz, 'perfil');
const baixados = join(raiz, 'navegador');
const pequeno = randomBytes(4096);
const anexo = randomBytes(256 * 1024);
const semCookie = [];
let puxa, falhas, site, navegador;

try {
    mkdirSync(baixados);
    puxa = await subirPuxa(raiz);
    falhas = await subirFalhas('ubuntu-26.04-desktop-arm64.iso', 8, 1024);
    site = await servidor(async (pedido, resposta) => {
        if (pedido.url === '/entrar') {
            resposta.writeHead(200, { 'Content-Type': 'text/html', 'Set-Cookie': 'sessao=1; Path=/' });
            return resposta.end('<!doctype html><title>Entrou</title>');
        }
        const eOAnexo = pedido.url === '/anexo.bin';
        if (eOAnexo && !pedido.headers.cookie?.includes('sessao=1')) {
            semCookie.push(pedido.headers['user-agent'] ?? '');
            return resposta.writeHead(403).end();
        }
        const corpo = eOAnexo ? anexo : pequeno;
        resposta.writeHead(200, {
            'Content-Type': 'application/octet-stream',
            'Content-Disposition': `attachment; filename="${pedido.url.slice(1)}"`,
            'Content-Length': corpo.length,
        });
        // Devagar: sobra tempo para um cancelamento, se a extensão mandasse.
        resposta.write(corpo.subarray(0, corpo.length / 2));
        await dormir(eOAnexo ? 1500 : 0);
        resposta.end(corpo.subarray(corpo.length / 2));
    });

    navegador = new Navegador(perfil);
    const { id } = await navegador.pedir('Extensions.loadUnpacked', { path: join(RAIZ, 'extensao') });
    await navegador.pedir('Browser.setDownloadBehavior', {
        behavior: 'allow', downloadPath: baixados, eventsEnabled: true,
    });

    const opcoes = await navegador.abrir(`chrome-extension://${id}/opcoes.html`);
    await esperar('as opções preenchidas', () => opcoes(`document.querySelector('#porta').value !== ''`));
    assert.equal(await opcoes(`document.querySelector('#porta').value`), '4260');
    assert.equal(await opcoes(`document.querySelector('#assumir').checked`), false);
    await opcoes(`
        document.querySelector('#porta').value = '${puxa.porta}';
        document.querySelector('#token').value = ${JSON.stringify(puxa.token)};
        document.querySelector('button').click();
    `);
    const resultado = await esperar('o teste de conexão', () => opcoes(
        `document.querySelector('#resultado').textContent.match(/^(Conectado|Salvo, mas).*/)?.[0]`,
    ));
    assert.match(resultado, /^Conectado ao Puxa /);
    console.log('ok - a extensão carregou e as opções conectam na API');

    await navegador.baixar(site.url('/pequeno.bin'), 'completed');
    await dormir(1000);
    assert.deepEqual(await puxa.lista(), []);
    console.log('ok - "assumir downloads" desligado de fábrica: o navegador baixa e o Puxa não entra');

    await opcoes(`document.querySelector('#assumir').click()`);
    await esperar('a opção salva', () => opcoes(`chrome.storage.local.get('assumir').then((a) => a.assumir)`));

    const entrar = await navegador.abrir(site.url('/entrar'));
    assert.equal(await entrar('document.cookie'), 'sessao=1');
    await navegador.baixar(site.url('/anexo.bin'), 'completed');
    assert.equal(semCookie.length, 1, 'o Puxa pediu o anexo sem a sessão e recebeu 403');
    assert.deepEqual(await puxa.lista(), []);
    assert.deepEqual(readFileSync(join(baixados, 'anexo.bin')), anexo);
    console.log('ok - anexo que exige cookie: a API recusa e o navegador conclui');

    await navegador.baixar(falhas.url, 'canceled');
    console.log('ok - o navegador cancelou o download dele');
    const download = await puxa.acabar(falhas.url);
    assert.equal(download.situacao.tipo, 'concluido', download.situacao.motivo);
    assert.equal(download.tamanho_esperado, falhas.tamanho);
    assert.equal(sha(download.situacao.caminho), falhas.sha);
    const noNavegador = join(baixados, 'ubuntu-26.04-desktop-arm64.iso');
    assert.equal(existsSync(noNavegador), false);
    console.log('ok - o Puxa recebeu o download e o arquivo tem o SHA-256 da origem');

    await puxa.parar();
    await navegador.baixar(falhas.url, 'completed');
    assert.equal(sha(noNavegador), falhas.sha);
    console.log('ok - com a API fora do ar o navegador concluiu');
} finally {
    await navegador?.fechar();
    await puxa?.parar();
    await falhas?.parar();
    site?.fechar();
    if (navegador) await conferirQueNaoSobrou(perfil);
    rmSync(raiz, { recursive: true, force: true, maxRetries: 5 });
}
