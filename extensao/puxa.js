export class Puxa {
    static PADRAO = { porta: 4260, token: '', assumir: false };

    static PRAZO = 15_000;

    ajustes() {
        return chrome.storage.local.get(Puxa.PADRAO);
    }

    async versao() {
        return (await this.pedir('/v1/ping', 200)).puxa;
    }

    adicionar(download) {
        return this.pedir('/v1/downloads', 201, download);
    }

    async pedir(caminho, esperado, corpo) {
        const { porta, token } = await this.ajustes();
        let resposta;
        let recebido;
        try {
            resposta = await fetch(`http://127.0.0.1:${Number(porta)}${caminho}`, {
                method: corpo ? 'POST' : 'GET',
                headers: { Authorization: `Bearer ${token}` },
                body: corpo && JSON.stringify(corpo),
                redirect: 'error',
                signal: AbortSignal.timeout(Puxa.PRAZO),
            });
            recebido = await resposta.json();
        } catch {
            throw new Error('o Puxa não respondeu nesta porta (ele está aberto?)');
        }
        if (resposta.status === 401) {
            throw new Error('o token não confere; copie de novo para as opções da extensão');
        }
        if (resposta.status !== esperado) {
            throw new Error(recebido?.erro ?? `resposta inesperada (${resposta.status})`);
        }
        return recebido;
    }
}
