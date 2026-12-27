# Sonus

Una app de escritorio para Windows que reproduce Spotify con tu cuenta Premium y casi no gasta memoria.
Tiene tu biblioteca, buscador, cola, controles y música en segundo plano desde la bandeja. Está hecha
desde cero en Rust, pesa 1,1 MB y es solo para uso personal, sin fines comerciales. No es un producto de Spotify.

![Sonus con una canción sonando](docs/capturas/sonando.png)

<sub>Todas las capturas usan un catálogo inventado.</sub>

## Cuánta memoria usa

Es la columna Memoria del Administrador de tareas, en MB, medida en un Windows real.

| Situación | Meta en total | De eso, la app | Medido: la app | Lo más que puede llegar a sumar todo |
|---|---:|---:|---:|---:|
| Ventana abierta, con música | 75 | 15 | **2,6** (7,3 recién usada) | 67 |
| En la bandeja, con música | 66 | 6 | **1,8** | 62 |
| En pausa más de 10 minutos | 6 | 6 | **0,5** | 0,5, porque el motor se apaga |

El sonido lo pone [Soloist](https://developer.spotify.com/documentation/soloist), el motor oficial de
Spotify, que corre aparte. Sin cuenta no puede sonar, así que lo que ocupa mientras suena no se pudo medir
aquí: por eso la última columna no es una medición, sino el máximo posible con el tope que Windows le hace
respetar al motor. Cuando la uses, Sonus va anotando cada caso y lo muestra al hacer clic en la cifra de
memoria, abajo a la izquierda.

## Instalarla

Se hace una sola vez y toma unos cinco minutos. Al abrirla por primera vez, la misma ventana te lleva por los
pasos 2 a 4, con botones que abren cada página.

1. **Descarga** [`Sonus.exe`](https://github.com/Bacchi701/sonus/raw/medicion/Sonus.exe)
   y ábrelo. Se instala solo: queda en el menú Inicio y en Aplicaciones instaladas, y después puedes borrar el archivo
   descargado. No pide permisos de administrador. Como no tiene un certificado pagado, Windows avisa que no conoce al autor: si el navegador pregunta, elige
   **Conservar**, y la primera vez que lo abras, **Más información** y después **Ejecutar de todas formas**.
2. **Conecta tu biblioteca.** Spotify pide que cada persona registre su propia app. En
   [el panel](https://developer.spotify.com/dashboard) elige *Create app*, ponle cualquier nombre y descripción,
   pega `http://127.0.0.1:8898/chincol` en *Redirect URI*, marca *Web API* y guarda. Después copia el
   *Client ID* en Sonus. Esa dirección termina en `chincol`, el primer nombre de la app, para que siga sirviendo
   lo que ya estaba registrado.
3. **Instala el motor de sonido.** Crea tu [clave de Soloist](https://developer.spotify.com/dashboard/soloist)
   y pégala. Sonus descarga el motor desde Spotify y revisa su firma digital antes de usarlo.
4. **Empareja.** Si Windows pregunta por el firewall, permite las redes privadas. Abre la app oficial de Spotify
   en este computador, o en tu celular conectado a la misma red, pon cualquier canción, toca el icono de
   dispositivos y elige **Sonus**. Si desde una no conecta, prueba desde la otra.

Para tenerla a mano, búscala en el menú Inicio, haz clic derecho y elige **Anclar a Inicio**. Después puedes
desinstalar la app oficial, porque Sonus no la necesita.

Si tu Windows 11 tiene encendido el *Control inteligente de aplicaciones*, no deja abrir ningún programa sin
certificado ni permite excepciones. En ese caso hay que apagarlo en Seguridad de Windows, Control de
aplicaciones y navegador.

### Actualizarla

Descarga el `Sonus.exe` nuevo y ábrelo. Cierra la que estaba abierta, aunque sea Chincol, su primer nombre, ocupa su lugar
y sigue con tu cuenta, tu motor y tus ajustes. Si antes la usabas como archivo suelto, borra ese archivo y vuelve a
anclarla desde el menú Inicio.

## Usarla

| Tecla | Qué hace |
|---|---|
| Escribir cualquier cosa, o Ctrl + F | Buscar |
| Espacio | Pausar o seguir |
| Ctrl + → y Ctrl + ← | Canción siguiente y anterior |
| Ctrl + ↑ y Ctrl + ↓ | Volumen |
| Ctrl + 1, 2 y 3 | Listas, álbumes y artistas |
| Flechas, Intro | Moverse por las listas y reproducir |
| Alt + ← o Retroceso | Volver |
| F5 | Volver a leer tu biblioteca |

Al cerrar la ventana la música sigue y queda el icono junto al reloj. Clic en el icono para volver, clic
derecho para pausar, saltar o salir. Las teclas multimedia del teclado funcionan siempre. Si suspendes el equipo,
la música se pausa y te espera en el mismo punto.

Con clic derecho sobre una canción puedes agregarla a la cola, guardarla, ir a su álbum o a su artista y
abrirla en Spotify. En los ajustes puedes hacer que parta con Windows, igualar el volumen entre canciones y
elegir colores claros u oscuros. Si no eliges, siguen a los de Windows.

La barra de abajo es también la línea de tiempo: se va llenando con la canción. Pasa el puntero para ver el minuto y haz
clic en cualquier parte libre para saltar ahí.

Spotify suena en un solo lugar a la vez. Si pones música en el celular, Sonus muestra lo que suena allá y no lo
interrumpe. Cuando pulses reproducir, la música pasa a este equipo y sigue en el mismo segundo.

<p>
  <img src="docs/capturas/oscuro.png" alt="Tema oscuro con el menú de una canción" width="552">
  <img src="docs/capturas/angosta.png" alt="La misma ventana, angosta" width="271">
</p>

## Si algo no resulta

| Qué pasa | Qué hacer |
|---|---|
| La página de Spotify da un error en vez de pedirte permiso | El *Client ID* quedó mal copiado, o la *Redirect URI* no es idéntica a la del paso 2 |
| Sonus no aparece entre los dispositivos | Revisa que el celular esté en la misma red, que el firewall permita las redes privadas y que no haya una VPN encendida |
| «Spotify no aceptó la conexión» al emparejar | La clave de Soloist tiene que ser de la misma cuenta Premium. Pulsa **Cambiar la clave** |
| «Sin conexión con Spotify, reintentando» | Nada: Sonus insiste solo durante 10 minutos y sigue donde iba |
| Se salta una canción | Spotify no la entregó en dos intentos. Sonus lo dice y sigue con la próxima |

## Seguridad

- Entras en la página de Spotify, en tu navegador. Sonus nunca ve tu contraseña.
- El permiso queda cifrado y ligado a tu cuenta de Windows. La clave de Soloist la guarda el propio motor.
- El motor solo se ejecuta si la firma digital es válida y es de Spotify AB.
- Solo habla con servidores de Spotify y siempre cifrado. No tiene telemetría ni manda nada a nadie más.
- **Ajustes, Desconectar y borrar mis datos** quita todo de tu equipo y comprueba que de verdad se borró.

El detalle, con las amenazas que se revisaron, está en [docs/diseno.md](docs/diseno.md#seguridad).

## Lo que conviene saber

- Spotify hace caducar el permiso de la biblioteca a los 6 meses y cada versión de Soloist a los 90 días. El
  motor se renueva solo. El permiso se vuelve a pedir con un clic.
- La calidad del sonido la decide Soloist y no se puede elegir. Los ajustes muestran la que está
  sonando.
- Es solo para uso personal y sin fines comerciales, como piden las reglas de Spotify. No compartas el motor ni tus
  claves: Sonus descarga el motor desde Spotify en cada equipo, y cada persona crea sus propias claves.
- No tiene letras, edición de listas, ecualizador ni descarga para escuchar sin conexión.

## Quitarla

En Configuración de Windows, **Aplicaciones instaladas**, busca Sonus y elige **Desinstalar**. Cierra la app y borra el
programa, el motor, tu permiso, la clave y los ajustes.

## Desarrollo

El código está en dos partes: `src/nucleo` es lógica pura y se prueba en cualquier sistema, `src/plataforma`
es todo lo que toca Windows. Hay un Spotify de mentira para probar la app sin cuenta.

```sh
cargo test --lib                                  # lógica, en cualquier sistema
cargo build --release                             # la app, en Windows

# Contra el Spotify de mentira
cargo build --release --features simulacion --bin Sonus --example soloist_simulado
python herramientas/medir.py --app target/release/Sonus.exe --motor target/release/examples/soloist_simulado.exe
```

Para sacar una versión nueva, lanza **Probar** en la pestaña Actions. Compila en un Windows real, corre las
pruebas, revisa el ejecutable con el antivirus, usa la app como lo haría una persona y mide la memoria. Deja las
cifras y las capturas en la rama `medicion`, y cambia el ejecutable de esa rama solo si todo salió bien.
