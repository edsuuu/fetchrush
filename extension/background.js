import { Fetchrush } from './fetchrush.js';

class Background {
    constructor(fetchrush) {
        this.fetchrush = fetchrush;
    }

    start() {
        chrome.runtime.onInstalled.addListener(() => this.createMenu());
        chrome.contextMenus.onClicked.addListener((click) => this.send(click));
        chrome.downloads.onCreated.addListener((download) => this.takeOver(download));
        chrome.action.onClicked.addListener(() => chrome.runtime.openOptionsPage());
    }

    createMenu() {
        chrome.contextMenus.removeAll(() => chrome.contextMenus.create({
            id: 'fetchrush',
            title: 'Baixar com Fetchrush',
            contexts: ['link'],
            targetUrlPatterns: ['http://*/*', 'https://*/*'],
        }));
    }

    async send({ linkUrl }) {
        try {
            await this.fetchrush.add({ url: linkUrl });
            await this.notify('ok', 'O Fetchrush recebeu o link');
        } catch (error) {
            await this.notify('!', `O Fetchrush não recebeu o link: ${error.message}`);
        }
    }

    async takeOver({ id, url, finalUrl, totalBytes, state }) {
        const address = finalUrl || url;
        const { takeOver } = await this.fetchrush.settings();
        if (!takeOver || state !== 'in_progress' || !/^https?:/i.test(address) || !(totalBytes > 0)) {
            return;
        }
        try {
            await this.fetchrush.add({ url: address, size: totalBytes, take_over: true });
        } catch (error) {
            await this.notify('!', `O navegador continua este download: ${error.message}`);
            return;
        }
        await chrome.downloads.cancel(id);
        await this.notify('ok', 'O Fetchrush assumiu o download');
    }

    async notify(badge, text) {
        await chrome.action.setBadgeText({ text: badge });
        await chrome.action.setTitle({ title: text });
    }
}

new Background(new Fetchrush()).start();
