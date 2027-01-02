(() => {
	const { base } = document.documentElement.dataset;
	const root = document.body;
	const { title: tid, entry: eid } = root.dataset;
	const total = Number(root.dataset.pages);
	const $ = id => document.getElementById(id);
	const pages = $('pages');
	const single = $('single');
	const controls = $('controls');
	const strip = $('strip');
	const pageUrl = number => `${base}api/page/${tid}/${eid}/${number}`;

	// Preferences keep the keys and values used before the redesign.
	const stored = (key, fallback) => localStorage.getItem(key) ?? fallback;
	const prefs = {
		mode: stored('mode', 'continuous') === 'paged' ? 'paged' : 'continuous',
		fit: stored('fitType', 'vert'),
		gap: Number(stored('margin', 5)),
		preload: Number(stored('preloadLookahead', 5)),
		animate: stored('enableFlipAnimation', 'true') === 'true',
		double: stored('doublePages', 'false') === 'true',
		coverAlone: stored('coverAlone', 'true') === 'true',
		rightToLeft: stored('enableRightToLeft', 'false') === 'true',
	};

	let current = Number(root.dataset.page);
	let longPages = false;
	let ready = false;
	let sizes = []; // of all pages, in order

	// ---------- double pages ----------

	// Two pages side by side need a window that is wider than tall.
	const landscape = matchMedia('(orientation: landscape)');
	const doubled = () => prefs.mode === 'paged' && prefs.double && landscape.matches;
	const isWide = number => sizes[number - 1].width > sizes[number - 1].height;
	/** The first and last page of what is shown together with this page. */
	const spreadOf = number => {
		if (!ready || !doubled()) return [number, number];
		for (let first = 1; ;) {
			// A wide page is a scan of two pages already, so it stands alone.
			const alone = first === total || (first === 1 && prefs.coverAlone) || isWide(first) || isWide(first + 1);
			const last = alone ? first : first + 1;
			if (number <= last) return [first, last];
			first = last + 1;
		}
	};

	// ---------- progress ----------

	let savedPage = Number(root.dataset.progress);
	let saving = Promise.resolve();

	/**
	 * Save on the first and last page, every five pages, and on every page of
	 * long-strip books. `exact` saves any other page too, when leaving.
	 * A finished entry is being read again once a few pages in. Having a look at its
	 * start, or flipping back a little from its end, does not reopen it.
	 */
	const save = exact => {
		// The entry is finished once its last page shows, also as the second of two.
		const page = spreadOf(current)[1] === total ? total : current;
		if (page === savedPage) return;
		const few = Math.min(5, Math.max(1, Math.floor(total / 4)));
		if (savedPage === total && (page === 1 || page < few || total - page < few)) return;
		if (!exact && !longPages && page !== 1 && page !== total && Math.abs(page - savedPage) < 5) return;
		const previous = savedPage;
		savedPage = page;
		saving = fetch(`${base}api/progress/${tid}/${page}?eid=${encodeURIComponent(eid)}`, { method: 'PUT', keepalive: true })
			.then(response => response.json())
			.then(data => {
				if (!data.success) throw new Error(data.error);
				$('save-error').hidden = true;
			})
			.catch(error => {
				console.error('Failed to save the reading progress', error);
				savedPage = previous;
				$('save-error').hidden = false;
			});
	};

	const showPosition = () => {
		const [first, last] = spreadOf(current);
		$('page-number').textContent = `${first === last ? first : `${first}–${last}`} / ${total}`;
		$('seek').value = current;
		markStrip();
	};
	let settling;
	const pageChanged = () => {
		showPosition();
		// Wait for scrolling to pause: browsers limit how often the URL may change.
		clearTimeout(settling);
		settling = setTimeout(() => {
			history.replaceState(history.state, '', `${base}reader/${tid}/${eid}/${current}`);
			save(false);
		}, 300);
	};
	const setCurrent = number => {
		const next = Math.min(Math.max(number, 1), total);
		if (next === current) return;
		current = next;
		pageChanged();
	};

	addEventListener('pagehide', () => save(true));
	document.addEventListener('visibilitychange', () => {
		if (document.visibilityState === 'hidden') save(true);
	});

	// ---------- leaving ----------

	// Go back to the page the reader was opened from. Entries opened from inside
	// the reader replace each other in the history, so one step back is enough.
	const FROM_KEY = 'reader-opened-from-app';
	const referrer = document.referrer && new URL(document.referrer);
	if (!referrer || !referrer.href.startsWith(location.origin + base) || referrer.pathname === `${base}login`) {
		sessionStorage.removeItem(FROM_KEY);
	} else if (!referrer.pathname.startsWith(`${base}reader/`)) {
		sessionStorage.setItem(FROM_KEY, 'true');
	}

	const saved = () => {
		save(true);
		return Promise.race([saving, new Promise(resolve => setTimeout(resolve, 1500))]);
	};
	const exit = async () => {
		await saved();
		if (sessionStorage.getItem(FROM_KEY) && canGoBack()) history.back();
		else location.replace(root.dataset.exitUrl);
	};

	// ---------- controls ----------

	let shownAt = 0; // scroll position when the controls were opened
	const toggleControls = show => {
		controls.hidden = !show;
		if (!show) return;
		shownAt = scrollY;
		buildStrip();
		markStrip();
	};

	/** Load strip images only when they stay in view, to spare slow disks. */
	const waiting = new Map();
	const stripObserver = new IntersectionObserver(entries => {
		for (const { target, isIntersecting } of entries) {
			clearTimeout(waiting.get(target));
			if (!isIntersecting) continue;
			waiting.set(target, setTimeout(() => {
				target.src = target.dataset.src;
				stripObserver.unobserve(target);
			}, 200));
		}
	}, { root: strip });
	const buildStrip = () => {
		if (strip.childElementCount) return;
		for (let number = 1; number <= total; number++) {
			const button = document.createElement('button');
			button.type = 'button';
			button.dataset.page = number;
			button.className = 'relative h-20 w-14 shrink-0 overflow-hidden rounded border-2 border-transparent bg-base-300 aria-[current]:border-primary';
			button.setAttribute('aria-label', `Page ${number}`);
			const image = document.createElement('img');
			image.alt = '';
			image.decoding = 'async';
			image.fetchPriority = 'low';
			image.className = 'size-full object-cover';
			image.dataset.src = `${pageUrl(number)}?preview`;
			button.append(image);
			strip.append(button);
			stripObserver.observe(image);
		}
	};
	const markStrip = () => {
		if (controls.hidden || !strip.childElementCount) return;
		strip.querySelectorAll('[aria-current]').forEach(button => button.removeAttribute('aria-current'));
		const [first, last] = spreadOf(current);
		for (let number = first; number <= last; number++) strip.children[number - 1].setAttribute('aria-current', 'page');
		const button = strip.children[current - 1];
		strip.scrollLeft = button.offsetLeft - (strip.clientWidth - button.offsetWidth) / 2;
	};

	// ---------- pages ----------

	/**
	 * Scroll mode: every page has its final size up front. Pages load in reading
	 * order: on a slow connection, pages loading side by side would all arrive
	 * late, including the one on the screen.
	 */
	const loading = new Set();
	const loaded = new Set();
	const loadPages = () => {
		if (!ready || prefs.mode === 'paged') return;
		const box = number => pages.children[number - 1].getBoundingClientRect();
		const wanted = [];
		let visible = 0;
		for (let number = current; number <= total; number++) {
			const onScreen = box(number).top < innerHeight;
			if (!onScreen && number > current + prefs.preload) break;
			wanted.push(number);
			if (onScreen) visible++;
		}
		if (current > 1) {
			// The page before may still show above the current one. Otherwise it is
			// only worth loading once nothing else is, for scrolling back.
			if (box(current - 1).bottom > 0) {
				wanted.unshift(current - 1);
				visible++;
			} else if (wanted.every(number => loaded.has(number))) {
				wanted.push(current - 1);
			}
		}

		for (const number of loading) {
			if (wanted.includes(number)) continue;
			pages.children[number - 1].removeAttribute('src');
			loading.delete(number);
		}
		const shown = wanted.slice(0, visible);
		for (const [index, number] of wanted.entries()) {
			// One by one on the screen; then two at once ahead, so a fast connection
			// does not wait for the disk in between.
			if (shown.some(page => loading.has(page)) || (index >= visible && loading.size >= 2)) break;
			if (loading.has(number) || loaded.has(number)) continue;
			loading.add(number);
			pages.children[number - 1].src = pageUrl(number);
		}
	};
	const pageLoaded = event => {
		const number = [...pages.children].indexOf(event.target) + 1;
		loading.delete(number);
		loaded.add(number);
		loadPages();
	};
	pages.addEventListener('load', pageLoaded, true);
	pages.addEventListener('error', pageLoaded, true);

	const buildPages = () => {
		// The first page may still be loading. Moving its image keeps that going.
		const first = $('first-page');
		const opened = current;
		sizes.forEach(({ width, height }, index) => {
			const image = index + 1 === opened ? first : document.createElement('img');
			image.alt = `Page ${index + 1}`;
			image.width = width || 1000;
			image.height = height || 1000;
			image.style.setProperty('--ratio', image.height / image.width);
			if (width && width < 50) {
				image.className = 'spine';
				image.style.width = `${width}px`;
				image.style.height = `${height}px`;
			}
			pages.append(image);
		});
		first.removeAttribute('id');
		(first.complete ? loaded : loading).add(opened);
	};

	const goTo = number => {
		setCurrent(spreadOf(number)[0]);
		if (prefs.mode === 'paged') {
			showSingle();
		} else {
			pages.children[current - 1].scrollIntoView();
			shownAt = scrollY;
		}
	};

	const preloaded = new Set();
	/** Load the next pages one after another, until another page is shown. */
	const preload = async (after, shown) => {
		const last = Math.min(after + prefs.preload, total);
		for (let number = after + 1; number <= last && shown.isConnected; number++) {
			if (preloaded.has(number)) continue;
			preloaded.add(number);
			await new Promise(resolve => {
				const image = new Image();
				image.onload = image.onerror = resolve;
				image.src = pageUrl(number);
			});
		}
	};
	const showSingle = direction => {
		const [first, last] = spreadOf(current);
		const images = [];
		for (let number = first; number <= last; number++) {
			const image = document.createElement('img');
			image.alt = `Page ${number}`;
			const { width, height } = sizes[number - 1];
			if (width && height) Object.assign(image, { width, height });
			if (direction && prefs.animate) image.className = direction > 0 ? 'from-right' : 'from-left';
			images.push(image);
		}
		const settled = images.map(image => new Promise(resolve => {
			image.onload = image.onerror = resolve;
		}));
		images.forEach((image, index) => { image.src = pageUrl(first + index); });
		Promise.all(settled).then(() => preload(last, images[0]));
		const mirrored = images.length > 1 && prefs.rightToLeft;
		single.replaceChildren(...(mirrored ? images.reverse() : images));
		// Pages in their real size can be wider than the window: start at the first one.
		scrollTo(mirrored ? root.scrollWidth : 0, 0);
	};
	/** `side` is 1 for the right of the screen and -1 for the left. */
	const flip = side => {
		const [first, last] = spreadOf(current);
		const next = side === (prefs.rightToLeft ? -1 : 1) ? last + 1 : first - 1;
		if (next < 1) return;
		if (next > total) {
			openSheet($('end-sheet'));
			return;
		}
		setCurrent(spreadOf(next)[0]);
		showSingle(side);
	};

	const applyGap = () => root.style.setProperty('--page-gap', `${prefs.gap}px`);
	const applyMode = () => {
		const paged = prefs.mode === 'paged';
		pages.hidden = $('end').hidden = paged;
		single.hidden = !paged;
		document.querySelectorAll('[data-only]').forEach(element => {
			element.hidden = element.dataset.only !== prefs.mode;
		});
		document.querySelectorAll('[data-mode]').forEach(button => {
			const active = button.dataset.mode === prefs.mode;
			button.classList.toggle('btn-primary', active);
			button.setAttribute('aria-pressed', active);
		});
		$('cover-alone').closest('label').hidden = !prefs.double;
		single.dataset.fit = prefs.fit;
		applyGap();
		if (paged) {
			showSingle();
		} else {
			single.replaceChildren();
			pages.children[current - 1].scrollIntoView();
			shownAt = scrollY;
			loadPages();
		}
		showPosition();
	};
	landscape.addEventListener('change', () => {
		if (ready && prefs.mode === 'paged' && prefs.double) applyMode();
	});

	/** The current page is the last one whose top is in the upper third of the screen. */
	const trackScroll = () => {
		if (!ready || prefs.mode === 'paged') return;
		const line = innerHeight / 3;
		let number = current;
		while (number < total && pages.children[number].getBoundingClientRect().top <= line) number++;
		while (number > 1 && pages.children[number - 1].getBoundingClientRect().top > line) number--;
		if (pages.lastElementChild.getBoundingClientRect().bottom <= innerHeight) number = total;
		setCurrent(number);
		loadPages();
		if (!controls.hidden && Math.abs(scrollY - shownAt) > 60) toggleControls(false);
	};
	let ticking = false;
	addEventListener('scroll', () => {
		if (ticking) return;
		ticking = true;
		requestAnimationFrame(() => {
			ticking = false;
			trackScroll();
		});
	}, { passive: true });
	addEventListener('resize', loadPages);

	// ---------- events ----------

	const reading = event => {
		if (!ready) return;
		if (prefs.mode === 'paged' && controls.hidden) {
			if (event.clientX < innerWidth * 0.3) return flip(-1);
			if (event.clientX > innerWidth * 0.7) return flip(1);
		}
		toggleControls(controls.hidden);
	};
	pages.addEventListener('click', reading);
	single.addEventListener('click', reading);

	strip.addEventListener('click', event => {
		const button = event.target.closest('button');
		if (button) goTo(Number(button.dataset.page));
	});
	$('seek').addEventListener('input', event => goTo(Number(event.target.value)));
	$('open-entries').addEventListener('click', () => {
		openSheet($('entries-sheet'));
		$('entries-sheet').querySelector('[aria-current]')?.scrollIntoView({ block: 'center' });
	});
	$('open-settings').addEventListener('click', () => openSheet($('settings-sheet')));
	document.querySelectorAll('[data-exit]').forEach(button => button.addEventListener('click', exit));
	document.querySelectorAll('a[data-switch]').forEach(link => link.addEventListener('click', async event => {
		if (event.metaKey || event.ctrlKey || event.shiftKey) return;
		event.preventDefault();
		await saved();
		location.replace(link.href);
	}));

	document.querySelectorAll('[data-mode]').forEach(button => button.addEventListener('click', () => {
		prefs.mode = button.dataset.mode;
		localStorage.setItem('mode', prefs.mode);
		applyMode();
	}));
	const setting = (id, name, key, read, apply = applyMode) => {
		const input = $(id);
		if (input.type === 'checkbox') input.checked = prefs[name];
		else input.value = prefs[name];
		input.addEventListener('input', () => {
			prefs[name] = read(input);
			localStorage.setItem(key, prefs[name]);
			apply();
			showValues();
		});
	};
	const showValues = () => {
		$('gap-value').textContent = `${prefs.gap} px`;
		$('preload-value').textContent = prefs.preload;
	};
	// In scroll mode the pages move, so the current one has to be found again.
	setting('gap', 'gap', 'margin', input => Number(input.value), () => (prefs.mode === 'paged' ? applyGap() : applyMode()));
	setting('fit', 'fit', 'fitType', input => input.value);
	setting('preload', 'preload', 'preloadLookahead', input => Number(input.value));
	setting('double-pages', 'double', 'doublePages', input => input.checked);
	setting('cover-alone', 'coverAlone', 'coverAlone', input => input.checked);
	setting('animate', 'animate', 'enableFlipAnimation', input => input.checked);
	setting('right-to-left', 'rightToLeft', 'enableRightToLeft', input => input.checked);
	showValues();

	addEventListener('keydown', event => {
		if (!ready || document.querySelector('dialog[open]') || event.target.matches('input, select')) return;
		if (event.key === 'Escape') toggleControls(controls.hidden);
		if (prefs.mode !== 'paged') return;
		if (event.key === 'ArrowLeft' || event.key === 'k') flip(-1);
		if (event.key === 'ArrowRight' || event.key === 'j') flip(1);
	});

	// ---------- start ----------

	// The page the reader opens on is already in the HTML, so it shows while the
	// sizes of all pages are still being read.
	const start = async () => {
		$('load-error').hidden = true;
		try {
			const response = await fetch(`${base}api/dimensions/${tid}/${eid}`);
			const data = await response.json();
			if (!data.success) throw new Error(data.error);
			sizes = data.dimensions;
			longPages = sizes.reduce((sum, { width, height }) => sum + height / width, 0) / sizes.length > 2;
			buildPages();
		} catch (error) {
			console.error('Failed to get the page dimensions', error);
			$('load-error').hidden = false;
			return;
		}
		history.scrollRestoration = 'manual';
		ready = true;
		applyMode();
		pageChanged();
	};
	$('retry').addEventListener('click', start);
	start();
})();
