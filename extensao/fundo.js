import { Puxa } from './puxa.js';

class Fundo {
    constructor(puxa) {
        this.puxa = puxa;
    }

    ligar() {
        chrome.runtime.onInstalled.addListener(() => this.criarMenu());
        chrome.contextMenus.onClicked.addListener((clique) => this.baixar(clique));
        chrome.downloads.onCreated.addListener((download) => this.assumir(download));
        chrome.action.onClicked.addListener(() => chrome.runtime.openOptionsPage());
    }

    criarMenu() {
        chrome.contextMenus.removeAll(() => chrome.contextMenus.create({
            id: 'puxa',
            title: 'Baixar com Puxa',
            contexts: ['link'],
            targetUrlPatterns: ['http://*/*', 'https://*/*'],
        }));
    }

    async baixar({ linkUrl }) {
        try {
            await this.puxa.adicionar({ url: linkUrl });
            await this.avisar('ok', 'O Puxa recebeu o link');
        } catch (erro) {
            await this.avisar('!', `O Puxa não recebeu o link: ${erro.message}`);
        }
    }

    async assumir({ id, url, finalUrl, totalBytes, state }) {
        const endereco = finalUrl || url;
        const { assumir } = await this.puxa.ajustes();
        if (!assumir || state !== 'in_progress' || !/^https?:/i.test(endereco) || !(totalBytes > 0)) {
            return;
        }
        try {
            await this.puxa.adicionar({ url: endereco, tamanho: totalBytes, assumir: true });
        } catch (erro) {
            await this.avisar('!', `O navegador continua este download: ${erro.message}`);
            return;
        }
        await chrome.downloads.cancel(id);
        await this.avisar('ok', 'O Puxa assumiu o download');
    }

    async avisar(selo, texto) {
        await chrome.action.setBadgeText({ text: selo });
        await chrome.action.setTitle({ title: texto });
    }
}

new Fundo(new Puxa()).ligar();
