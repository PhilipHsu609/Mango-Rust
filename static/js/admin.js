/** Scan the library; `onProgress` receives the number of folders done and in total. */
const scanLibrary = async onProgress => {
	let scanning = true;
	const timer = setInterval(async () => {
		try {
			const progress = await send('GET', '/api/admin/scan_progress');
			if (scanning && progress.scanning && progress.total > 0) onProgress(progress.completed, progress.total);
		} catch {
			// Progress is cosmetic; the scan request reports real failures.
		}
	}, 500);
	try {
		return await send('POST', '/api/admin/scan');
	} finally {
		scanning = false;
		clearInterval(timer);
	}
};

(() => {
	const $ = id => document.getElementById(id);
	const fail = text => {
		$('page-message').textContent = text;
		$('page-message').hidden = !text;
		if (text) $('page-message').scrollIntoView({ block: 'center' });
	};

	// ---------- buttons that send requests: data-request="METHOD url|METHOD url" ----------

	const confirmation = $('confirm-sheet');
	let confirmed = null;
	const run = async button => {
		button.disabled = true;
		fail('');
		try {
			for (const request of button.dataset.request.split('|')) await send(...request.split(' '));
			location.reload();
		} catch (error) {
			button.disabled = false;
			fail(error.message);
		}
	};
	document.addEventListener('click', event => {
		const button = event.target.closest('[data-request]');
		if (!button) return;
		if (!button.dataset.confirm) {
			run(button);
			return;
		}
		confirmed = button;
		$('confirm-title').textContent = button.dataset.confirm;
		$('confirm-text').textContent = button.dataset.confirmText;
		$('confirm-yes').textContent = button.dataset.confirmLabel;
		openSheet(confirmation);
	});
	$('confirm-yes')?.addEventListener('click', () => {
		confirmation.close();
		run(confirmed);
	});

	// ---------- dashboard ----------

	const status = button => button.querySelector('[role="status"]');

	$('scan')?.addEventListener('click', async event => {
		const button = event.currentTarget;
		if (button.ariaDisabled === 'true') return;
		button.ariaDisabled = 'true';
		fail('');
		status(button).textContent = 'Scanning…';
		try {
			const result = await scanLibrary((done, total) => {
				status(button).textContent = `${done} of ${total}`;
			});
			status(button).textContent = `${result.titles} titles in ${(result.milliseconds / 1000).toFixed(1)} s`;
		} catch (error) {
			status(button).textContent = '';
			fail(`The scan failed. ${error.message}`);
		}
		button.ariaDisabled = null;
	});

	const thumbnails = $('thumbnails');
	if (thumbnails) {
		let running = false;
		/** The server reports 0 both before the first and after the last thumbnail. */
		const follow = async () => {
			try {
				const { progress } = await send('GET', '/api/admin/thumbnail_progress');
				if (progress > 0) {
					running = true;
					status(thumbnails).textContent = `${(progress * 100).toFixed(1)}%`;
				} else if (running) {
					running = false;
					status(thumbnails).textContent = 'Done';
				}
			} catch {
				// The next round tries again.
			}
			if (running) setTimeout(follow, 1000);
		};
		thumbnails.addEventListener('click', async () => {
			if (running) return;
			fail('');
			status(thumbnails).textContent = 'Starting…';
			try {
				await send('POST', '/api/admin/generate_thumbnails');
				running = true;
				setTimeout(follow, 1000);
			} catch (error) {
				status(thumbnails).textContent = '';
				fail(`Thumbnails could not be generated. ${error.message}`);
			}
		});
		follow();
	}

	const themes = document.querySelectorAll('[name="theme"]');
	themes.forEach(theme => {
		theme.checked = theme.value === (localStorage.getItem('theme') ?? 'dark');
		theme.addEventListener('change', () => {
			localStorage.setItem('theme', theme.value);
			applyTheme();
		});
	});
})();
