/** The path the app is served under, ending with a slash. */
const BASE = document.documentElement.dataset.base;

/** Send a request to the JSON API; failures throw an Error with a readable message. */
const send = async (method, url, body) => {
	const response = await fetch(url, { method, body });
	const text = await response.text();
	let data;
	try {
		data = text ? JSON.parse(text) : {};
	} catch {
		// Auth and extractor rejections are plain text; proxies answer with a page.
		const readable = response.status < 500 && text.length < 200 && text;
		throw Object.assign(new Error(readable || `The server answered with an error (${response.status}).`), { status: response.status });
	}
	if (!response.ok || data.success === false || data.error) {
		throw Object.assign(new Error(data.error || data.message || `The server answered with an error (${response.status}).`), { status: response.status });
	}
	return data;
};

(() => {
	const $ = id => document.getElementById(id);

	/** The newest request for the content of each sheet. */
	const requested = new Map();
	/**
	 * Fill a sheet with an HTML fragment from the server and open it. Resolves to
	 * whether it did: when other content was requested meanwhile, nothing happens.
	 */
	const openWith = async (dialog, url) => {
		const request = Symbol(url);
		requested.set(dialog, request);
		try {
			const response = await fetch(url);
			if (!response.ok || response.redirected) throw new Error(`Could not load ${url}`);
			const content = await response.text();
			if (requested.get(dialog) !== request) return false;
			dialog.querySelector('[data-content]').innerHTML = content;
		} catch (error) {
			if (requested.get(dialog) !== request) return false;
			throw error;
		}
		openSheet(dialog);
		return true;
	};

	// ---------- every page ----------

	// A page restored by the Back button would show outdated reading progress.
	addEventListener('pageshow', event => {
		const [navigation] = performance.getEntriesByType('navigation');
		const cached = navigation?.type === 'back_forward' && navigation.transferSize === 0;
		if (event.persisted || cached) location.reload();
	});

	document.addEventListener('click', event => {
		const opener = event.target.closest('[data-open-sheet]');
		if (opener) openSheet($(opener.dataset.openSheet));

		const link = event.target.closest('a');
		if (!link || event.metaKey || event.ctrlKey || event.shiftKey) return;
		if ('replace' in link.dataset) {
			event.preventDefault();
			location.replace(link.href);
		}
		// Back to wherever this page was opened from, if that was in the app and in this tab.
		if ('back' in link.dataset && canGoBack() && document.referrer.startsWith(location.origin + BASE) && !document.referrer.includes('/login')) {
			event.preventDefault();
			history.back();
		}
	});
	if (location.hash === '#account' && $('account-sheet')) openSheet($('account-sheet'));

	// The sort order is saved by the request, so it need not stay in the address.
	if (new URLSearchParams(location.search).has('sort') && !document.querySelector('[data-sort-in-address]')) {
		history.replaceState(history.state, '', location.pathname + location.hash);
	}

	// ---------- rows that scroll sideways, moved with the mouse ----------

	// A turn of the wheel belongs to the row it started on until the wheel rests.
	// Turns that start elsewhere, or on a row that is at its end, scroll the page.
	const PIXELS = [1, 40, innerWidth]; // per unit of `deltaMode`: pixels, lines, pages
	let turning = null;
	let goal = 0;
	let lastWheel = -Infinity;
	const end = row => row.scrollWidth - row.clientWidth;
	addEventListener('wheel', event => {
		const rested = event.timeStamp - lastWheel > 300;
		lastWheel = event.timeStamp;
		if (!rested) return;
		const row = event.target.closest?.('.row-scroller');
		turning = row && (event.deltaY > 0 ? row.scrollLeft < end(row) - 1 : row.scrollLeft > 0) ? row : null;
		goal = row?.scrollLeft;
	}, { capture: true, passive: true });

	document.querySelectorAll('.row-scroller').forEach(row => {
		row.addEventListener('wheel', event => {
			const sideways = event.shiftKey || Math.abs(event.deltaX) > Math.abs(event.deltaY);
			if (turning !== row || sideways || event.ctrlKey) return;
			event.preventDefault();
			const distance = event.deltaY * PIXELS[event.deltaMode];
			// A notch of a mouse wheel moves about a card; touchpads send many small steps.
			const notch = Math.abs(distance) >= 50;
			goal = Math.max(0, Math.min(end(row), goal + distance * (notch ? 2 : 1)));
			const smooth = notch && !matchMedia('(prefers-reduced-motion: reduce)').matches;
			row.scrollTo({ left: goal, behavior: smooth ? 'smooth' : 'instant' });
		}, { passive: false });

		let start = null; // where the mouse button went down
		let dragged = false;
		row.addEventListener('pointerdown', event => {
			dragged = false;
			start = event.pointerType === 'mouse' && event.button === 0 ? { x: event.clientX, left: row.scrollLeft } : null;
		});
		row.addEventListener('pointermove', event => {
			if (!start) return;
			const distance = event.clientX - start.x;
			if (!dragged) {
				if (Math.abs(distance) < 6) return;
				dragged = true;
				row.setPointerCapture(event.pointerId);
				row.classList.add('dragging');
			}
			row.scrollTo({ left: start.left - distance, behavior: 'instant' });
		});
		const release = () => {
			start = null;
			row.classList.remove('dragging');
		};
		row.addEventListener('pointerup', release);
		row.addEventListener('pointercancel', release);
		// Otherwise the browser drags the link or cover under the mouse instead ...
		row.addEventListener('dragstart', event => event.preventDefault());
		// ... and letting go opens it.
		row.addEventListener('click', event => {
			if (!dragged) return;
			dragged = false;
			event.preventDefault();
			event.stopPropagation();
		}, true);
	});

	// ---------- theme picker ----------

	const saved = { palette: localStorage.getItem('palette') ?? 'catppuccin', theme: localStorage.getItem('theme') ?? 'dark' };
	document.querySelectorAll('[name="palette"], [name="theme"]').forEach(choice => {
		choice.checked = choice.value === saved[choice.name];
		choice.addEventListener('change', () => {
			localStorage.setItem(choice.name, choice.value);
			applyTheme();
		});
	});
	applyTheme();

	// ---------- title sheet ----------

	// The open title is part of the address (#title=ID), so Back closes the sheet
	// and returning from the reader or the title page opens it again.
	const titleSheet = $('title-sheet');
	const titleInAddress = () => new URLSearchParams(location.hash.slice(1)).get('title');
	const showTitle = async () => {
		const id = titleInAddress();
		if (!id) {
			requested.delete(titleSheet);
			if (titleSheet.open) titleSheet.close();
			return;
		}
		try {
			await openWith(titleSheet, `${BASE}book/${encodeURIComponent(id)}/sheet`);
		} catch {
			history.replaceState(null, '', location.pathname + location.search);
		}
	};
	if (titleSheet) {
		document.addEventListener('click', event => {
			const link = event.target.closest('a[data-title-sheet]');
			if (!link || event.metaKey || event.ctrlKey || event.shiftKey || titleSheet.contains(link)) return;
			event.preventDefault();
			const address = `#title=${encodeURIComponent(link.dataset.titleSheet)}`;
			// While another title is still loading, this one takes its place.
			if (titleInAddress()) history.replaceState(history.state, '', address);
			else history.pushState({ titleSheet: true }, '', address);
			showTitle();
		});
		titleSheet.addEventListener('close', () => {
			if (!titleInAddress()) return;
			if (history.state?.titleSheet) history.back();
			else history.replaceState(null, '', location.pathname + location.search);
		});
		titleSheet.addEventListener('sheet-expand', () => {
			location.href = `${BASE}book/${encodeURIComponent(titleInAddress())}`;
		});
		addEventListener('popstate', showTitle);
		showTitle();
	}

	// ---------- options ----------

	const options = $('options-sheet');
	if (options) {
		const message = text => {
			const element = options.querySelector('[data-message]');
			element.textContent = text;
			element.hidden = !text;
		};
		const show = name => {
			message('');
			options.querySelectorAll('[data-section], [data-edit]').forEach(section => {
				section.hidden = (section.dataset.section ?? 'edit') !== name;
			});
			options.querySelector('.sheet-body').scrollTop = 0;
		};
		/**
		 * Run a change with its button disabled, and report a failure in the sheet,
		 * unless the sheet shows something else by then.
		 */
		const attempt = async (button, action) => {
			button.disabled = true;
			message('');
			try {
				await action();
			} catch (error) {
				button.disabled = false;
				if (button.isConnected) message(error.message);
			}
		};

		const askDelete = async button => {
			const url = button.dataset.delete;
			const preview = await send('GET', url);
			// The sheet was closed, or shows another entry or section by now.
			if (!options.open || !button.checkVisibility()) return;
			// Kept on the button, so it always belongs to the entry shown with it.
			options.querySelector('[data-delete-confirm]').dataset.deleteConfirm =
				`${url}?${new URLSearchParams({ size: preview.size_bytes, mtime_ns: preview.mtime_ns })}`;
			options.querySelector('[data-delete-size]').textContent = preview.size_label;
			options.querySelector('[data-delete-last]').hidden = !preview.removes_title;
			show('delete');
			options.querySelector('[data-section="delete"] [data-show="menu"]').focus();
		};
		const confirmDelete = async button => {
			button.textContent = 'Deleting…';
			try {
				const result = await send('DELETE', button.dataset.deleteConfirm);
				if (result.warnings.length) window.alert(result.warnings.join('\n'));
				if (result.removes_title && document.querySelector('[data-title-page]')) location.replace(result.redirect);
				else location.reload();
			} catch (error) {
				button.textContent = 'Delete file';
				// No answer, or a proxy gave up while the server was still working.
				if (!error.status || [502, 504].includes(error.status)) {
					throw new Error('The request did not finish. The file may have been deleted; reload to check.');
				}
				throw error;
			}
		};

		const askMove = (target, name, isNew) => {
			show('confirm');
			options.querySelector('[data-move-to]').textContent = name;
			options.querySelector('[data-move-new]').hidden = !isNew;
			const button = options.querySelector('[data-move]');
			button.dataset.target = JSON.stringify(target);
			button.focus();
		};
		const move = async button => {
			const body = { entries: JSON.parse(button.dataset.moveEntries), ...JSON.parse(button.dataset.target) };
			const result = await send('POST', button.dataset.move, new Blob([JSON.stringify(body)], { type: 'application/json' }));
			const problems = [...result.kept.map(({ name, reason }) => `${name}: ${reason}`), ...result.warnings];
			if (!result.moved) throw new Error(`Nothing was moved. ${problems.join('\n')}`);
			if (problems.length) window.alert(problems.join('\n'));
			if (result.removes_title && document.querySelector('[data-title-page]')) {
				location.replace(result.title_id ? `${BASE}book/${result.title_id}` : `${BASE}library`);
			} else location.reload();
		};

		document.addEventListener('click', event => {
			const button = event.target.closest('button, a');
			if (!button) return;
			const { dataset } = button;
			if (dataset.options) {
				openWith(options, dataset.options).then(opened => {
					if (!opened) return;
					// On the title's own page its link would lead nowhere.
					const page = document.querySelector('[data-title-page]')?.dataset.titlePage;
					const link = options.querySelector('[data-title-link]');
					if (link?.dataset.titleLink === page) link.closest('li').remove();
				}).catch(() => location.reload());
			} else if (dataset.progress && options.contains(button)) {
				attempt(button, async () => {
					await send('PUT', dataset.progress);
					location.reload();
				});
			} else if (dataset.show) {
				show(dataset.show);
			} else if (dataset.delete) {
				attempt(button, async () => {
					await askDelete(button);
					button.disabled = false;
				});
			} else if ('deleteConfirm' in dataset) {
				attempt(button, () => confirmDelete(button));
			} else if (dataset.moveTitle) {
				askMove({ title: dataset.moveTitle }, dataset.moveName, false);
			} else if (dataset.move) {
				attempt(button, () => move(button));
			} else if (dataset.removeTag) {
				attempt(button, async () => {
					await send('DELETE', options.querySelector('[data-tags]').dataset.tags + encodeURIComponent(dataset.removeTag));
					location.reload();
				});
			}
		});

		options.addEventListener('submit', event => {
			const form = event.target;
			if (form.method === 'dialog') return;
			event.preventDefault();
			const { submitter } = event;
			if ('moveFolder' in form.dataset) {
				const name = form.elements.folder.value.trim();
				const known = [...$('all-folders').options].some(folder => folder.value === name);
				askMove({ new_folder: name }, name, !known);
				return;
			}
			if ('addTag' in form.dataset) {
				attempt(submitter, async () => {
					const tag = form.elements.tag.value.trim();
					if (!tag) throw new Error('Enter a tag first.');
					await send('PUT', options.querySelector('[data-tags]').dataset.tags + encodeURIComponent(tag));
					location.reload();
				});
				return;
			}
			attempt(submitter, async () => {
				const { titleId, entryId } = form.dataset;
				const { sort, cover } = form.elements;
				const query = values => new URLSearchParams({ ...(entryId && { eid: entryId }), ...values });
				if (sort.value.trim() !== sort.defaultValue) {
					await send('PUT', `${BASE}api/admin/sort_title/${titleId}?${query(sort.value.trim() && { name: sort.value.trim() })}`);
				}
				if (cover.files.length) {
					const body = new FormData();
					body.append('file', cover.files[0]);
					await send('POST', `${BASE}api/admin/upload/cover?${query({ tid: titleId })}`, body);
				}
				location.reload();
			});
		});
	}

	// ---------- library search ----------

	const search = $('library-search');
	if (search) {
		const titles = [...$('titles').querySelectorAll('[data-search]')];
		let request = null;
		let timer;
		const apply = () => {
			const query = search.value.trim().toLowerCase();
			let found = 0;
			for (const title of titles) {
				title.hidden = !title.dataset.search.includes(query);
				if (!title.hidden) found++;
			}
			clearTimeout(timer);
			request?.abort();
			// Keep the search in the address, so returning from the reader restores it.
			const address = new URL(location.href);
			if (query) address.searchParams.set('q', search.value.trim());
			else address.searchParams.delete('q');
			if (address.href !== location.href) history.replaceState(history.state, '', address);
			const results = $('entry-results');
			if (!query) {
				results?.replaceChildren();
				$('search-status').hidden = true;
				return;
			}
			const foundTitles = `${found} ${found === 1 ? 'title' : 'titles'}`;
			if (!results) {
				$('search-status').textContent = foundTitles;
				$('search-status').hidden = false;
				return;
			}
			timer = setTimeout(async () => {
				request = new AbortController();
				try {
					const response = await fetch(`${BASE}library/entries?${new URLSearchParams({ q: query })}`, { signal: request.signal });
					if (!response.ok) throw new Error(response.statusText);
					results.innerHTML = await response.text();
					const entries = Number(results.querySelector('[data-total]')?.dataset.total ?? 0);
					$('search-status').textContent = `${foundTitles}, ${entries} ${entries === 1 ? 'entry' : 'entries'}`;
				} catch (error) {
					if (error.name === 'AbortError') return;
					$('search-status').textContent = 'Entries could not be searched.';
				}
				$('search-status').hidden = false;
			}, 200);
		};
		search.addEventListener('input', apply);
		search.value = new URLSearchParams(location.search).get('q') ?? '';
		if (search.value) apply();
	}

	// ---------- choosing several entries ----------

	const bar = $('select-bar');
	if (bar) {
		const list = $('contents');
		const entries = [...list.querySelectorAll('[data-entry]:not(:has(.is-broken))')];
		const selected = () => entries.filter(entry => entry.getAttribute('aria-selected') === 'true');
		const count = () => {
			$('select-count').textContent = `${selected().length} selected`;
		};
		const select = (entry, on) => {
			entry.setAttribute('aria-selected', on);
			count();
		};
		const setMode = on => {
			bar.hidden = !on;
			list.classList.toggle('selecting', on);
			entries.forEach(entry => on ? select(entry, false) : entry.removeAttribute('aria-selected'));
		};
		document.addEventListener('click', async event => {
			const action = event.target.closest('[data-select]')?.dataset.select;
			if (action === 'start') {
				options.close();
				setMode(true);
			} else if (action === 'done') {
				setMode(false);
			} else if (action === 'all') {
				const all = selected().length < entries.length;
				entries.forEach(entry => select(entry, all));
			} else if (action) {
				const ids = selected().map(entry => entry.dataset.entry);
				if (!ids.length) return;
				const title = document.querySelector('[data-title-page]').dataset.titlePage;
				if (action === 'move') {
					openWith(options, `${BASE}book/${title}/move?entries=${ids}`).catch(() => location.reload());
					return;
				}
				try {
					const response = await fetch(`${BASE}api/bulk_progress/${action}/${title}`, {
						method: 'PUT',
						headers: { 'Content-Type': 'application/json' },
						body: JSON.stringify({ ids }),
					});
					const data = await response.json();
					if (!data.success) throw new Error(data.error);
					location.reload();
				} catch (error) {
					$('select-count').textContent = `Failed: ${error.message}`;
				}
			} else if (list.classList.contains('selecting')) {
				const entry = event.target.closest('[data-entry]');
				if (!entry) return;
				event.preventDefault();
				if (entries.includes(entry)) select(entry, entry.getAttribute('aria-selected') !== 'true');
			}
		});
	}
})();
