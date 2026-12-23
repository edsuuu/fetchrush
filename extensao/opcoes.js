import { Puxa } from './puxa.js';

class Opcoes {
    constructor(puxa) {
        this.puxa = puxa;
        this.porta = document.querySelector('#porta');
        this.token = document.querySelector('#token');
        this.assumir = document.querySelector('#assumir');
        this.resultado = document.querySelector('#resultado');
    }

    async abrir() {
        const ajustes = await this.puxa.ajustes();
        this.porta.value = ajustes.porta;
        this.token.value = ajustes.token;
        this.assumir.checked = ajustes.assumir;
        document.querySelector('#opcoes').addEventListener('submit', (envio) => this.salvar(envio));
        this.assumir.addEventListener('change', () => chrome.storage.local.set({ assumir: this.assumir.checked }));
        await this.mostrarUltimoAviso();
    }

    async salvar(envio) {
        envio.preventDefault();
        await chrome.storage.local.set({
            porta: this.porta.valueAsNumber,
            token: this.token.value.trim(),
            assumir: this.assumir.checked,
        });
        this.resultado.textContent = 'Salvo. Testando a conexão...';
        try {
            this.resultado.textContent = `Conectado ao Puxa ${await this.puxa.versao()}.`;
        } catch (erro) {
            this.resultado.textContent = `Salvo, mas sem conexão: ${erro.message}.`;
        }
    }

    async mostrarUltimoAviso() {
        if (await chrome.action.getBadgeText({})) {
            const titulo = await chrome.action.getTitle({});
            document.querySelector('#ultimo').textContent = `Último aviso: ${titulo}`;
            await chrome.action.setBadgeText({ text: '' });
        }
    }
}

await new Opcoes(new Puxa()).abrir();
