//! Salida del motor: consola por defecto; la interfaz grafica la redirige a un canal.
use std::cell::RefCell;
use std::sync::mpsc::Sender;

/// Lo que el motor comunica mientras trabaja.
#[derive(Debug, Clone)]
pub enum Event {
    Log(String),
    /// Un elemento terminado (para la barra de progreso).
    Step,
    /// Fin del trabajo, con el numero de fallos.
    Done(usize),
}

thread_local! {
    // Por hilo: cada trabajo en segundo plano (y cada prueba) tiene su propio canal.
    static SINK: RefCell<Option<Sender<Event>>> = const { RefCell::new(None) };
}

pub fn set_sink(tx: Option<Sender<Event>>) {
    SINK.with(|s| *s.borrow_mut() = tx);
}

pub fn emit(s: String) {
    let sent = SINK.with(|k| match k.borrow().as_ref() {
        Some(tx) => {
            let _ = tx.send(Event::Log(s.clone()));
            true
        }
        None => false,
    });
    if !sent {
        println!("{s}");
    }
}

pub fn step() {
    SINK.with(|k| {
        if let Some(tx) = k.borrow().as_ref() {
            let _ = tx.send(Event::Step);
        }
    });
}

#[macro_export]
macro_rules! say {
    ($($a:tt)*) => { $crate::out::emit(format!($($a)*)) };
}
