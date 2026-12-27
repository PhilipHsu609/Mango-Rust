document.addEventListener('click', event => {
	const button = event.target.closest('[data-show-password]');
	if (!button) return;
	const input = button.parentElement.querySelector('input');
	const shown = input.type === 'password';
	input.type = shown ? 'text' : 'password';
	button.setAttribute('aria-pressed', shown);
});

document.getElementById('change-password')?.addEventListener('submit', async event => {
	event.preventDefault();
	const form = event.target;
	const button = form.querySelector('[type="submit"]');
	const message = document.getElementById('password-message');
	const say = (text, ok) => {
		message.textContent = text;
		message.classList.toggle('alert-success', ok);
		message.classList.toggle('alert-error', !ok);
		message.hidden = false;
	};
	const { current_password, new_password } = Object.fromEntries(new FormData(form));
	button.disabled = true;
	try {
		const response = await fetch(`${BASE}api/user/change-password`, {
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify({ current_password, new_password }),
		});
		if (!response.ok) throw new Error(await response.text() || 'The password could not be changed.');
		form.reset();
		say('Password changed.', true);
	} catch (error) {
		say(error.message, false);
	}
	button.disabled = false;
});

document.getElementById('logout-others')?.addEventListener('click', async ({ target }) => {
	const message = document.getElementById('logout-others-message');
	target.disabled = true;
	message.textContent = '';
	try {
		const response = await fetch(`${BASE}api/user/logout-other-devices`, { method: 'POST' });
		if (!response.ok) throw new Error(await response.text());
		message.textContent = 'Your other devices are logged out.';
	} catch {
		message.textContent = 'That did not work. Your other devices are still logged in.';
	}
	target.disabled = false;
});
