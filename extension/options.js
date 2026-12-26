import { Fetchrush } from './fetchrush.js';

class Options {
    constructor(fetchrush) {
        this.fetchrush = fetchrush;
        this.port = document.querySelector('#port');
        this.token = document.querySelector('#token');
        this.takeOver = document.querySelector('#take-over');
        this.result = document.querySelector('#result');
    }

    async open() {
        const settings = await this.fetchrush.settings();
        this.port.value = settings.port;
        this.token.value = settings.token;
        this.takeOver.checked = settings.takeOver;
        document.querySelector('#options').addEventListener('submit', (event) => this.save(event));
        this.takeOver.addEventListener('change', () => chrome.storage.local.set({ takeOver: this.takeOver.checked }));
        await this.showLastNotice();
    }

    async save(event) {
        event.preventDefault();
        await chrome.storage.local.set({
            port: this.port.valueAsNumber,
            token: this.token.value.trim(),
            takeOver: this.takeOver.checked,
        });
        this.result.textContent = 'Salvo. Testando a conexão...';
        try {
            this.result.textContent = `Conectado ao Fetchrush ${await this.fetchrush.version()}.`;
        } catch (error) {
            this.result.textContent = `Salvo, mas sem conexão: ${error.message}.`;
        }
    }

    async showLastNotice() {
        if (await chrome.action.getBadgeText({})) {
            const title = await chrome.action.getTitle({});
            document.querySelector('#last-notice').textContent = `Último aviso: ${title}`;
            await chrome.action.setBadgeText({ text: '' });
        }
    }
}

await new Options(new Fetchrush()).open();
