import { mount } from 'svelte';
import '@fontsource-variable/inter';
import './app.css';
import App from './App.svelte';
import { lockDownPage } from './lib/lockdown';

lockDownPage();

if (import.meta.env.DEV && !('__TAURI_INTERNALS__' in window)) await import('./dev/mock');

export default mount(App, { target: document.getElementById('app')! });
