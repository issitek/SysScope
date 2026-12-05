//! Mapeo de eventos de teclado de `crossterm` a teclas del núcleo.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use sysscope_core::events::Key;

/// Convierte un evento de teclado de crossterm en una [`Key`] del núcleo.
///
/// Devuelve `None` para eventos que deben ignorarse (por ejemplo, el *release*
/// de una tecla, dado que solo nos interesan las pulsaciones).
pub fn map_key(event: KeyEvent) -> Option<Key> {
    if event.kind == KeyEventKind::Release {
        return None;
    }
    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let alt = event.modifiers.contains(KeyModifiers::ALT);

    let key = match event.code {
        KeyCode::Char('c') if ctrl => Key::Ctrl('c'),
        KeyCode::Char(c) if ctrl => Key::Ctrl(c),
        KeyCode::Char(c) if alt => Key::Alt(c),
        KeyCode::Char(' ') => Key::Space,
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::F(n) => Key::F(n),
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Esc => Key::Esc,
        KeyCode::Enter => Key::Enter,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Delete => Key::Delete,
        KeyCode::Backspace => Key::Backspace,
        _ => Key::Other,
    };
    Some(key)
}
