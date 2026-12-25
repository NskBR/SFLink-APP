import { mount } from 'svelte';
import App from './App.svelte';
import './styles.css';
import './workspace.css';
mount(App, { target: document.getElementById('app')! });
import '@fontsource/inter/latin-400.css';
import '@fontsource/inter/latin-500.css';
import '@fontsource/inter/latin-600.css';
