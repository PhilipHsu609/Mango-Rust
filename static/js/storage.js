(() => {
	const $ = id => document.getElementById(id);
	/** Rendering thousands of rows takes seconds, so more are added on request. */
	const PAGE_SIZE = 100;

	let report = null;
	let sortKey = 'size';
	let descending = true;
	let limit = PAGE_SIZE;
	const expanded = new Set();

	const element = (tag, className, ...children) => {
		const node = document.createElement(tag);
		node.className = className;
		node.append(...children);
		return node;
	};
	const plural = (count, one, many) => `${count} ${count === 1 ? one : many}`;
	const formatBytes = bytes => {
		const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB', 'EiB'];
		const index = bytes === 0 ? 0 : Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
		return index === 0 ? `${bytes} B` : `${(bytes / 1024 ** index).toFixed(1)} ${units[index]}`;
	};
	const relativeTime = seconds => {
		// Clamp so a wrong clock never reads "in 2 minutes".
		const diff = Math.min(0, Math.round(seconds - Date.now() / 1000));
		if (-diff < 45) return 'just now';
		const format = new Intl.RelativeTimeFormat('en', { numeric: 'auto' });
		if (-diff >= 86400) return format.format(Math.trunc(diff / 86400), 'day');
		if (-diff >= 3600) return format.format(Math.trunc(diff / 3600), 'hour');
		return format.format(Math.min(-1, Math.trunc(diff / 60)), 'minute');
	};
	const hasKnownSize = title => title.complete || title.measured_entries > 0;
	const size = title => hasKnownSize(title) ? `${title.complete ? '' : '≥ '}${formatBytes(title.size_bytes)}` : 'Not measured';
	const countTitles = titles => titles.reduce((sum, title) => sum + 1 + countTitles(title.children), 0);
	const nestedIds = titles => titles.flatMap(title => title.children.length ? [title.id, ...nestedIds(title.children)] : []);

	// Scanner messages are technical; show a short label and keep the raw text as detail.
	const ISSUES = [
		[/^Archive error/i, 'Unreadable archive'],
		[/^Unable to scan region/, 'Could not read folder'],
		[/^Entry size has not been measured/, 'Size not measured yet'],
		[/^Unsafe or unsupported indexed payload/, 'Not counted: unsafe or unsupported file'],
		[/^Overlapping indexed payloads/, 'Not counted: overlaps another entry'],
		[/^Entry identity is shared/, 'Duplicate entry ID'],
		[/^Refresh failed/, 'Last refresh failed'],
		[/^Library scan task failed/, 'Part of the library was not scanned'],
		[/exceeds the representable/, 'Size too large to total'],
		[/permission denied/i, 'Permission denied'],
	];
	const issueLabel = issue => ISSUES.find(([pattern]) => pattern.test(issue.message))?.[1] ?? 'Problem';
	const issueSummary = issues => {
		const labels = new Set(issues.map(issueLabel));
		if (labels.size > 1) return `${issues.length} problems`;
		return issues.length === 1 ? issueLabel(issues[0]) : `${issues.length} × ${issueLabel(issues[0])}`;
	};
	const issueRows = issues => issues.map(issue => element('li', '',
		element('strong', '', issueLabel(issue)), ' ',
		element('span', 'wrap-anywhere opacity-70', `${issue.path || 'Library root'}: ${issue.message}`)));

	const compare = (a, b) => {
		// Unknown sizes always come last, not next to files of zero bytes.
		if (sortKey === 'size' && hasKnownSize(a) !== hasKnownSize(b)) return hasKnownSize(a) ? -1 : 1;
		const order = sortKey === 'size' ? a.size_bytes - b.size_bytes
			: a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' });
		return (descending ? -order : order) || a.path.localeCompare(b.path) || a.id.localeCompare(b.id);
	};
	const visibleRows = query => {
		const matches = title => title.name.toLocaleLowerCase().includes(query) || title.path.toLocaleLowerCase().includes(query);
		// A title stays when one inside it matches.
		const filter = titles => titles.map(title => ({ title, children: filter(title.children) }))
			.filter(node => matches(node.title) || node.children.length)
			.sort((a, b) => compare(a.title, b.title));
		const rows = [];
		const flatten = (nodes, depth) => {
			for (const { title, children } of nodes) {
				rows.push({ title, depth });
				if (query || expanded.has(title.id)) flatten(children, depth + 1);
			}
		};
		flatten(filter(report.titles), 0);
		return rows;
	};

	const row = ({ title, depth }, query) => {
		const link = element('a', 'link link-hover wrap-anywhere', title.name);
		link.href = `/book/${encodeURIComponent(title.id)}`;
		const entries = plural(title.entry_count, 'entry', 'entries');
		const details = element('div', 'text-sm wrap-anywhere opacity-70',
			title.path && title.path !== title.name ? `${title.path} · ${entries}` : entries);
		const text = element('div', 'min-w-0 flex-1 py-2.5', link, details);
		if (title.issues.length) {
			text.append(element('details', 'text-sm',
				element('summary', 'cursor-pointer py-1 text-warning', issueSummary(title.issues)),
				element('ul', 'grid gap-1', ...issueRows(title.issues))));
		}
		const amount = element('div', 'w-24 shrink-0 py-2.5 text-right text-sm tabular-nums', size(title));
		if (report.total_bytes && hasKnownSize(title)) {
			const bar = element('span', 'block h-full min-w-0.5 rounded-full bg-primary');
			bar.style.width = `${Math.min(100, title.size_bytes / report.total_bytes * 100)}%`;
			amount.append(element('span', 'mt-1.5 block h-1 overflow-hidden rounded-full bg-base-300', bar));
		}
		const item = element('li', 'flex items-start gap-2 px-3');
		item.style.paddingInlineStart = `${0.75 + Math.min(depth, 4)}rem`;
		if (title.children.length) {
			const open = Boolean(query) || expanded.has(title.id);
			const toggle = element('button', 'btn btn-ghost -ml-3 size-11 p-0', open ? '▾' : '▸');
			toggle.type = 'button';
			toggle.dataset.toggle = title.id;
			toggle.ariaExpanded = open;
			toggle.ariaLabel = `Titles in ${title.name}`;
			item.append(toggle);
		}
		item.append(text, amount);
		return item;
	};

	const showSummary = () => {
		const known = report.complete || report.titles.some(hasKnownSize);
		$('storage-total').textContent = known ? `${report.complete ? '' : '≥ '}${formatBytes(report.total_bytes)}` : 'Not measured';
		$('storage-summary').textContent = [
			plural(countTitles(report.titles), 'title', 'titles'),
			plural(report.titles.reduce((sum, title) => sum + title.entry_count, 0), 'entry', 'entries'),
			report.measured_at === null ? 'measurement time unknown' : `measured ${relativeTime(report.measured_at)}`,
			...(report.complete ? [] : ['incomplete, sizes are lower bounds']),
		].join(' · ');
	};
	const showRows = () => {
		const query = $('storage-search').value.trim().toLocaleLowerCase();
		const rows = visibleRows(query);
		$('storage-rows').replaceChildren(...rows.slice(0, limit).map(item => row(item, query)));
		$('storage-rows').hidden = !rows.length;
		$('storage-none').hidden = rows.length > 0;
		const more = Math.max(0, rows.length - limit);
		$('storage-more').hidden = !more;
		$('storage-more').textContent = `Show ${Math.min(PAGE_SIZE, more)} more (${more} hidden)`;
		const nested = nestedIds(report.titles);
		$('storage-expand').hidden = !nested.length;
		$('storage-expand').textContent = nested.every(id => expanded.has(id)) ? 'Collapse all' : 'Expand all';
		document.querySelectorAll('[data-storage-sort]').forEach(button => {
			const active = button.dataset.storageSort === sortKey;
			button.textContent = `${button.dataset.storageSort === 'size' ? 'Size' : 'Name'}${active ? (descending ? ' ↓' : ' ↑') : ''}`;
			button.classList.toggle('btn-active', active);
			button.ariaPressed = active;
		});
	};
	const showStale = () => {
		$('storage-stale').hidden = !report.stale;
	};
	const load = async () => {
		report = await send('GET', '/api/admin/storage');
		$('storage-error').hidden = true;
		showStale();
		showSummary();
		$('storage-issues').hidden = !report.issues.length;
		if (report.issues.length) {
			$('storage-issues').querySelector('summary').textContent = issueSummary(report.issues);
			$('storage-issues').querySelector('ul').replaceChildren(...issueRows(report.issues));
		}
		$('storage-list').hidden = !report.titles.length;
		if (report.titles.length) showRows();
	};
	const fail = (text, error) => {
		$('storage-error').textContent = `${text} ${error.message}`;
		$('storage-error').hidden = false;
	};

	const refresh = $('storage-refresh');
	refresh.addEventListener('click', async () => {
		refresh.disabled = true;
		refresh.textContent = 'Scanning…';
		try {
			await scanLibrary((done, total) => {
				refresh.textContent = `${done} of ${total}`;
			});
			await load();
		} catch (error) {
			if (report) {
				report.stale = true;
				showStale();
			}
			fail('The refresh failed.', error);
		}
		refresh.disabled = false;
		refresh.textContent = 'Refresh';
	});
	$('storage-search').addEventListener('input', () => {
		limit = PAGE_SIZE;
		showRows();
	});
	document.querySelectorAll('[data-storage-sort]').forEach(button => button.addEventListener('click', () => {
		const key = button.dataset.storageSort;
		descending = key === sortKey ? !descending : key === 'size';
		sortKey = key;
		limit = PAGE_SIZE;
		showRows();
	}));
	$('storage-more').addEventListener('click', () => {
		const next = limit;
		limit += PAGE_SIZE;
		showRows();
		$('storage-rows').children[next].querySelector('a').focus({ preventScroll: true });
	});
	$('storage-expand').addEventListener('click', () => {
		const nested = nestedIds(report.titles);
		const all = nested.every(id => expanded.has(id));
		expanded.clear();
		if (!all) nested.forEach(id => expanded.add(id));
		showRows();
	});
	$('storage-rows').addEventListener('click', event => {
		const id = event.target.closest('[data-toggle]')?.dataset.toggle;
		if (!id) return;
		if (!expanded.delete(id)) expanded.add(id);
		showRows();
		$('storage-rows').querySelector(`[data-toggle="${CSS.escape(id)}"]`).focus({ preventScroll: true });
	});
	// Keep "measured 2 minutes ago" current.
	setInterval(() => report && showSummary(), 30000);

	load().catch(error => {
		$('storage-summary').textContent = '';
		fail('Storage information could not be loaded.', error);
	}).finally(() => {
		refresh.disabled = false;
	});
})();
