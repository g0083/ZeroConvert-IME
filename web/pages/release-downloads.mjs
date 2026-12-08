const repository = 'g0083/ZeroConvert-IME';
const CACHE_KEY = 'zerocon-latest-release-v1';
const CACHE_TTL_MS = 10 * 60 * 1000;

export async function loadLatestDownloads(request = fetch) {
    try {
        const response = await request(`https://api.github.com/repos/${repository}/releases/latest`, { cache: 'no-cache' });
        if (!response.ok) return {};
        const { tag_name: tag, assets } = await response.json();
        if (typeof tag !== 'string' || !tag || !Array.isArray(assets)) return {};

        const versionedTag = tag.startsWith('v') ? tag : `v${tag}`;
        const candidates = {
            windows: [`ZeroConvert-IME-setup-${versionedTag}.exe`],
            android: [
                `ZeroConvert-IME-${versionedTag}-universal-debug.apk`,
                `ZeroConvert-IME-${versionedTag}-arm64-debug.apk`,
                `ZeroConvert-IME-${versionedTag}-release.apk`,
            ],
        };
        const links = {};
        for (const [platform, names] of Object.entries(candidates)) {
            const match = names.find(name => assets.some(asset => asset?.name === name && asset.state === 'uploaded'));
            if (match) {
                links[platform] = `https://github.com/${repository}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(match)}`;
            }
        }
        if (Object.keys(links).length) {
            Object.defineProperty(links, 'tag', { value: versionedTag, enumerable: false });
        }
        return links;
    } catch {
        // Keep the server-rendered links to the latest release if the API is unavailable.
        return {};
    }
}

function applyDownloads(downloads) {
    if (downloads.tag) {
        for (const badge of document.querySelectorAll('[data-latest-release-tag]')) {
            badge.textContent = downloads.tag;
            badge.hidden = false;
        }
    }
    for (const link of document.querySelectorAll('[data-platform-download]')) {
        const url = downloads[link.dataset.platformDownload];
        if (!url) continue;
        link.href = url;
        const icon = link.querySelector('[data-download-icon]');
        if (icon) icon.textContent = '↓';
    }
}

if (typeof document !== 'undefined') {
    let cached = null;
    try {
        const raw = JSON.parse(sessionStorage.getItem(CACHE_KEY) ?? 'null');
        if (raw && typeof raw === 'object' && Date.now() - raw.fetchedAt < CACHE_TTL_MS && raw.links) {
            cached = raw.links;
            if (raw.tag) Object.defineProperty(cached, 'tag', { value: raw.tag, enumerable: false });
        }
    } catch {
        cached = null;
    }
    if (cached) {
        applyDownloads(cached);
    } else {
        void loadLatestDownloads().then(downloads => {
            applyDownloads(downloads);
            if (downloads.tag) {
                try {
                    sessionStorage.setItem(CACHE_KEY, JSON.stringify({
                        tag: downloads.tag,
                        links: { ...downloads },
                        fetchedAt: Date.now(),
                    }));
                } catch {}
            }
        });
    }
}
