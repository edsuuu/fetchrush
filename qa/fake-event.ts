type Listener = (...values: any[]) => unknown;

export class FakeEvent {
    private readonly listeners: Listener[] = [];

    addListener(listener: Listener): void {
        this.listeners.push(listener);
    }

    async dispatch(...values: unknown[]): Promise<void> {
        await Promise.all(this.listeners.map((listener) => listener(...values)));
    }
}
