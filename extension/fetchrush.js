export class Fetchrush {
    static DEFAULTS = { port: 4260, token: '', takeOver: false };

    static TIMEOUT = 15_000;

    settings() {
        return chrome.storage.local.get(Fetchrush.DEFAULTS);
    }

    async version() {
        return (await this.request('/v1/ping', 200)).fetchrush;
    }

    add(download) {
        return this.request('/v1/downloads', 201, download);
    }

    async request(path, expected, body) {
        const { port, token } = await this.settings();
        let response;
        let received;
        try {
            response = await fetch(`http://127.0.0.1:${Number(port)}${path}`, {
                method: body ? 'POST' : 'GET',
                headers: { Authorization: `Bearer ${token}` },
                body: body && JSON.stringify(body),
                redirect: 'error',
                signal: AbortSignal.timeout(Fetchrush.TIMEOUT),
            });
            received = await response.json();
        } catch {
            throw new Error('o Fetchrush não respondeu nesta porta (ele está aberto?)');
        }
        if (response.status === 401) {
            throw new Error('o token não confere; copie de novo para as opções da extensão');
        }
        if (response.status !== expected) {
            throw new Error(received?.error ?? `resposta inesperada (${response.status})`);
        }
        return received;
    }
}
