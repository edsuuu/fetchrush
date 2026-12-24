import { FakeEvent } from './fake-event.ts';

export type BrowserDownload = { id: number; url: string; finalUrl: string; totalBytes: number; state: string };
type Settings = { port?: number; token?: string; takeOver?: boolean };
type Menu = { title: string; contexts: string[] };

export class FakeChrome {
    readonly installed = new FakeEvent();
    readonly canceled: number[] = [];
    readonly menus: Menu[] = [];
    badge = '';
    title = '';

    private readonly downloadCreated = new FakeEvent();
    private readonly menuClicked = new FakeEvent();
    private settings: Settings = {};
    private lastId = 0;

    install(): void {
        (globalThis as any).chrome = {
            runtime: { onInstalled: this.installed, openOptionsPage: () => {} },
            storage: { local: { get: async (defaults: Settings) => ({ ...defaults, ...this.settings }) } },
            downloads: { onCreated: this.downloadCreated, cancel: async (id: number) => this.canceled.push(id) },
            contextMenus: {
                onClicked: this.menuClicked,
                removeAll: (done: () => void) => {
                    this.menus.length = 0;
                    done();
                },
                create: (menu: Menu) => this.menus.push(menu),
            },
            action: {
                onClicked: new FakeEvent(),
                setBadgeText: ({ text }: { text: string }) => (this.badge = text),
                setTitle: ({ title }: { title: string }) => (this.title = title),
            },
        };
    }

    reset(settings: Settings): void {
        this.settings = settings;
        this.canceled.length = 0;
        this.badge = '';
        this.title = '';
    }

    async startDownload(url: string, totalBytes: number, changes: Partial<BrowserDownload> = {}): Promise<number> {
        const id = ++this.lastId;
        await this.downloadCreated.dispatch({ id, url, finalUrl: url, totalBytes, state: 'in_progress', ...changes });
        return id;
    }

    clickMenu(linkUrl: string): Promise<void> {
        return this.menuClicked.dispatch({ menuItemId: 'fetchrush', linkUrl });
    }
}
