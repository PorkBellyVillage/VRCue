import { mount } from 'svelte'
import './styles/theme.css'
import './styles/base.css'
import './styles/motion.css'
import App from './App.svelte'

import { refresh } from './lib/state.svelte'

await refresh()
mount(App, { target: document.getElementById('app')! })
