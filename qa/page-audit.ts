export class PageAudit {
    static overflow = (): string[] => {
        const width = document.documentElement.clientWidth;
        const outside = [...document.querySelectorAll('body *')]
            .filter((element) => {
                const box = element.getBoundingClientRect();
                const cut = element.scrollWidth > element.clientWidth + 1 && getComputedStyle(element).overflowX !== 'visible';
                return box.width > 0 && (box.right > width + 0.5 || cut);
            })
            .map((element) => `${element.tagName.toLowerCase()}.${element.className}`);
        if (document.documentElement.scrollWidth > width) outside.unshift('a página rola para o lado');
        return outside;
    };

    static poorLayout = (): string[] => {
        const width = document.documentElement.clientWidth;
        const shelf = document.querySelector('.shelf')!.getBoundingClientRect();
        const text = document.querySelector('main > p:not([class])')!;
        const problems: string[] = [];
        const demand = (met: boolean, problem: string) => met || problems.push(problem);

        const letter = Math.min(32, Math.max(20, 16 + width / 120));
        const bodySize = parseFloat(getComputedStyle(text).fontSize);
        demand(Math.abs(bodySize - letter) < 0.1, `texto com ${bodySize} px, e não ${letter}`);
        const column = text.getBoundingClientRect().width / width;
        demand(column > 0.55, `a coluna de texto ocupa só ${Math.round(column * 100)}% da tela`);
        demand(shelf.left === 0 && shelf.width === width && Math.abs(shelf.bottom - innerHeight) < 1, 'a prateleira não está presa no rodapé, de ponta a ponta');
        const firstLink = document.querySelector('a[data-case]')!.getBoundingClientRect();
        demand(firstLink.bottom <= shelf.top, 'o primeiro link de download não aparece inteiro na dobra');

        for (const element of document.querySelectorAll('main *, .shelf *')) {
            const written = [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent!.trim());
            const size = parseFloat(getComputedStyle(element).fontSize);
            const smallest = element.closest('.button') || (width < 360 && element.closest('.shelf')) ? 18 : 20;
            if (written && element.checkVisibility()) demand(size >= smallest, `letra de ${size} px em ${element.textContent!.trim().slice(0, 30)}`);
        }
        for (const code of document.querySelectorAll('pre code, .command code')) {
            const block = code.parentElement!;
            const limit = block.getBoundingClientRect().right - parseFloat(getComputedStyle(block).paddingRight);
            demand(code.getBoundingClientRect().right <= limit + 0.5, `comando passa do bloco: ${code.textContent!.slice(0, 30)}`);
        }
        return problems;
    };

    static lowContrast = (): string[] => {
        const luminance = (color: string) => color.match(/[\d.]+/g)!.slice(0, 3)
            .map((channel) => Number(channel) / 255)
            .map((channel) => (channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4))
            .reduce((sum, channel, index) => sum + channel * [0.2126, 0.7152, 0.0722][index], 0);
        const backgroundOf = (element: Element): string => {
            for (let current: Element | null = element; current; current = current.parentElement) {
                const color = getComputedStyle(current).backgroundColor;
                if (color !== 'rgba(0, 0, 0, 0)') return color;
            }
            return 'rgb(255, 255, 255)';
        };
        return [...document.querySelectorAll('body *')]
            .filter((element) => element.checkVisibility() && [...element.childNodes]
                .some((node) => node.nodeType === Node.TEXT_NODE && node.textContent!.trim()))
            .flatMap((element) => {
                const { color, fontSize, fontWeight } = getComputedStyle(element);
                const [lighter, darker] = [luminance(color), luminance(backgroundOf(element))].sort((left, right) => right - left);
                const ratio = (lighter + 0.05) / (darker + 0.05);
                const large = parseFloat(fontSize) >= 24 || (parseFloat(fontSize) >= 18.66 && Number(fontWeight) >= 700);
                return ratio < (large ? 3 : 4.5) ? [`${element.textContent!.trim().slice(0, 40)}: ${ratio.toFixed(2)}`] : [];
            });
    };

    static smallTargets = (): string[] => {
        const targets = [...document.querySelectorAll('a[href], button, input, summary, video')]
            .filter((element) => element.checkVisibility())
            .map((element) => ({
                name: element.textContent!.trim().slice(0, 40) || element.tagName,
                fixed: Boolean(element.closest('.shelf')),
                boxes: [...element.getClientRects()],
            }));
        const small = targets.flatMap(({ name, boxes }) => {
            const width = Math.max(...boxes.map((box) => box.width));
            const height = Math.min(...boxes.map((box) => box.height));
            return Math.min(width, height) < 44 ? [`${name}: ${width.toFixed(1)} x ${height.toFixed(1)}`] : [];
        });
        const overlapping = targets.flatMap((target, index) => targets.slice(index + 1)
            .filter((other) => other.fixed === target.fixed && target.boxes.some((box) => other.boxes.some((otherBox) => {
                const width = Math.min(box.right, otherBox.right) - Math.max(box.left, otherBox.left);
                const height = Math.min(box.bottom, otherBox.bottom) - Math.max(box.top, otherBox.top);
                return width > 1 && height > 1;
            })))
            .map((other) => `alvo por cima de outro: ${target.name} e ${other.name}`));
        return [...small, ...overlapping];
    };

    static brokenText = (oneLine: string): string[] => {
        const linesOf = (node: Node) => {
            const range = document.createRange();
            range.selectNodeContents(node);
            return [...range.getClientRects()].filter(({ width, height }) => width > 1 && height > 1);
        };
        const wrapped = [...document.querySelectorAll(oneLine)]
            .filter((element) => element.checkVisibility())
            .filter((element) => new Set(linesOf(element).map(({ top }) => Math.round(top))).size > 1)
            .map((element) => `quebrou em duas linhas: ${element.textContent!.trim()}`);

        const texts: { node: Text; box: DOMRect }[] = [];
        const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) {
            const node = walker.currentNode as Text;
            if (node.data.trim() && node.parentElement!.checkVisibility()) {
                texts.push(...linesOf(node).map((box) => ({ node, box })));
            }
        }
        const overlapping = texts.flatMap(({ node, box }, index) => texts.slice(index + 1)
            .filter(({ node: other, box: otherBox }) => {
                const layers = [node, other].map((text) => text.parentElement!.closest('.shelf'));
                const width = Math.min(box.right, otherBox.right) - Math.max(box.left, otherBox.left);
                const height = Math.min(box.bottom, otherBox.bottom) - Math.max(box.top, otherBox.top);
                return other !== node && layers[0] === layers[1] && width > 1 && height > 0.4 * Math.min(box.height, otherBox.height);
            })
            .map(({ node: other }) => `um por cima do outro: ${node.data.trim().slice(0, 30)} e ${other.data.trim().slice(0, 30)}`));
        return [...wrapped, ...overlapping];
    };

    static loadMedia = async (): Promise<string[]> => {
        await document.fonts.ready;
        await Promise.all([...document.images].map((image) => {
            image.loading = 'eager';
            return image.decode();
        }));
        const video = document.querySelector('video')!;
        const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
        const advance = async () => {
            video.scrollIntoView({ behavior: 'instant' });
            await video.play();
            while (video.currentTime === 0) await wait(50);
        };
        const stuck = wait(15_000).then(() => {
            const { readyState, networkState, paused, currentSrc, error } = video;
            const state = JSON.stringify({ readyState, networkState, paused, currentSrc, error: error?.message });
            throw new Error(`o vídeo não tocou em 15 s: ${state}`);
        });
        await Promise.race([advance(), stuck]);
        const played = video.currentSrc;
        video.load();
        scrollTo({ top: 0, behavior: 'instant' });
        return [video.poster, played, ...[...document.images].map((image) => image.currentSrc)]
            .filter((address) => address.includes('/media/'))
            .map((address) => address.split('/media/')[1]);
    };
}
