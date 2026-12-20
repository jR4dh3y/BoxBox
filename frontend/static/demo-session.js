if (!location.pathname.startsWith('/s/')) {
	fetch('/api/demo-time', { cache: 'no-store' })
		.then((response) => (response.ok ? response.text() : '0'))
		.then((remaining) => {
			if (Number(remaining) > 0) {
				setTimeout(() => location.replace('/'), Number(remaining) + 500);
			} else if (location.pathname !== '/') {
				location.replace('/');
			}
		});
}
