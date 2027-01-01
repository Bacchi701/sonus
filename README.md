# Sonus

Una app de escritorio para Windows y Linux que reproduce Spotify con tu cuenta Premium y casi no gasta memoria.
Tiene tu biblioteca, buscador, cola, controles y música en segundo plano desde la bandeja. Está hecha
desde cero en Rust y es un solo archivo, de 1,1 MB en Windows y 5,2 MB en Linux. Es solo para uso personal, sin fines
comerciales. No es un producto de Spotify.

![Sonus con una canción sonando](docs/capturas/sonando.png)

<sub>Todas las capturas usan un catálogo inventado.</sub>

## Cuánta memoria usa

En MB, medida en un Windows real y en un Plasma 6.8 completo. En los dos cuenta lo mismo: los datos que cada proceso tiene en
la RAM, sin las copias de lo que está en el disco. En Windows es la columna Memoria del Administrador de tareas.

| Situación | Meta en total | De eso, la app | La app en Windows | La app en Linux |
|---|---:|---:|---:|---:|
| Ventana abierta, con música | 75 | 15 | **2,6** (7,3 recién usada) | **5,1** (5,7 recién usada) |
| En la bandeja, con música | 66 | 6 | **1,8** | **0,6** |
| En pausa más de 10 minutos | 6 | 6 | **0,5** | **0,5** |

El sonido lo pone [Soloist](https://developer.spotify.com/documentation/soloist), el motor oficial de
Spotify, que corre aparte y se apaga a los 10 minutos en pausa. Sin cuenta no puede sonar, así que lo que ocupa mientras
suena no se pudo medir aquí.

- **En Windows** el sistema le hace respetar un tope de 56 MB. Con eso, lo más que puede llegar a sumar todo son 67 MB con
  la ventana abierta y 62 MB en la bandeja. Al tocar algo, como el volumen, la cifra puede saltar: el motor vuelve a ocupar
  lo que había soltado, y a los 5 segundos Sonus se lo pide de nuevo.
- **En Linux** un tope así cortaría la música. En Plasma y GNOME, Sonus le pide al sistema que aparte los datos que el motor
  no está usando, y lo repite con cada canción: quedan comprimidos en la RAM, donde hay zram, como en CachyOS y Fedora. Sin
  cuenta, el motor pasa de 5 a 0,2 MB. Con música no hay una cifra asegurada: en un equipo con CachyOS, el motor y la app
  sumaron entre 10 MB, un rato después de empezar cada canción, y 27, en los primeros segundos.

**El Monitor del sistema de Plasma muestra más**, porque cuenta también las copias de lo que está en el disco. El programa del
motor es sobre todo eso: recién abierto y sin cuenta, Sonus muestra 5 MB y ese monitor, 28. Son las mismas copias que el
sistema suelta solo cuando le falta memoria.

Cuando la uses, Sonus va anotando cada caso y lo muestra al hacer clic en la cifra de memoria, abajo a la izquierda.

## Instalarla

Se hace una sola vez y toma unos cinco minutos. Al abrirla por primera vez, la misma ventana te lleva por los
pasos 2 a 4, con botones que abren cada página.

1. **Descarga** el archivo de tu sistema y ábrelo. Se instala solo, sin permisos de administrador, y después puedes
   borrar lo que descargaste.
   - **Windows:** [`Sonus.exe`](https://github.com/Bacchi701/sonus/raw/medicion/Sonus.exe). Queda
     en el menú Inicio y en Aplicaciones instaladas. Como no tiene un certificado pagado, Windows avisa que no conoce al
     autor: si el navegador pregunta, elige **Conservar**, y la primera vez que lo abras, **Más información** y después
     **Ejecutar de todas formas**.
   - **Linux:** [`Sonus`](https://github.com/Bacchi701/sonus/raw/medicion-linux/Sonus). Queda en el
     menú de aplicaciones. El navegador lo guarda sin permiso para ejecutarse: Plasma te pregunta dos veces y se lo da al
     hacerle doble clic. En otro escritorio, o desde una terminal: `chmod +x Sonus && ./Sonus`.
2. **Conecta tu biblioteca.** Spotify pide que cada persona registre su propia app. En
   [el panel](https://developer.spotify.com/dashboard) elige *Create app*, ponle cualquier nombre y descripción,
   pega `http://127.0.0.1:8898/chincol` en *Redirect URI*, marca *Web API* y guarda. Después copia el
   *Client ID* en Sonus. Esa dirección termina en `chincol`, el primer nombre de la app, para que siga sirviendo
   lo que ya estaba registrado.
3. **Instala el motor de sonido.** Crea tu [clave de Soloist](https://developer.spotify.com/dashboard/soloist)
   y pégala. Sonus descarga el motor desde Spotify. En Windows revisa su firma digital antes de usarlo; el de Linux,
   Spotify no lo firma. Si a tu distribución le falta algo que el motor necesita, Sonus te da la orden que lo instala.
4. **Empareja.** Abre la app oficial de Spotify en el mismo computador, o en tu celular conectado a la misma red. Pon
   cualquier canción, toca el icono de dispositivos y elige **Sonus**. Se hace una sola vez.
   - **Windows:** si pregunta por el firewall, permite las redes privadas.
   - **Linux, desde el celular:** si el cortafuegos no lo deja entrar, como pasa en CachyOS recién instalado, Sonus te da
     una orden para pegar en una terminal. Le abre paso por una hora y después lo cierra sola.
   - **Linux, desde el mismo computador:** no hace falta abrir nada. En CachyOS y Arch la app oficial se instala con
     `sudo pacman -S spotify-launcher`, y en las demás distribuciones como dice
     [Spotify](https://www.spotify.com/download/linux/).

Después puedes desinstalar la app oficial, porque Sonus no la necesita.

Si tu Windows 11 tiene encendido el *Control inteligente de aplicaciones*, no deja abrir ningún programa sin
certificado ni permite excepciones. En ese caso hay que apagarlo en Seguridad de Windows, Control de
aplicaciones y navegador.

### En qué Linux anda

Se necesita un equipo x86 de 64 bits y una distribución con glibc 2.38 o más nueva, que es lo que pide el motor de Spotify:
CachyOS, Arch, Fedora 39, Ubuntu 24.04, Linux Mint 22, Debian 13, openSUSE Leap 16, o posteriores. En las más viejas Sonus
abre y explica por qué no puede sonar. Funciona en Wayland y en X11, con PipeWire o PulseAudio.

**Dónde se probó.** Una prueba automática la instala y la usa como lo haría una persona, en Wayland y en X11, dentro de
CachyOS, Arch, Fedora 45, openSUSE Tumbleweed, Linux Mint 22, Ubuntu 24.04 y 26.04 y Debian 13. Aparte se revisó en los
escritorios completos de Plasma 6.8, GNOME 46 con la bandeja de Ubuntu, Cinnamon 6.0 y XFCE. Todo eso fue con un Spotify de
mentira. El motor de verdad se instala, se enciende y contesta, y además suena con una cuenta Premium en un CachyOS con Plasma.

### Actualizarla

Descarga el archivo nuevo y ábrelo. Cierra la que estaba abierta, ocupa su lugar y sigue con tu cuenta, tu motor y tus
ajustes. En Windows también reemplaza a Chincol, su primer nombre. Si ahí la usabas como archivo suelto, borra ese archivo
y vuelve a anclarla desde el menú Inicio.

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

En un escritorio de Linux sin iconos junto al reloj, como GNOME sin extensiones, la música también sigue al cerrar la
ventana: para volver, abre Sonus otra vez. Si está en pausa, cerrar la ventana la termina.

Con clic derecho sobre una canción puedes agregarla a la cola, guardarla, ponerla en una de tus playlists o en una nueva,
quitarla de la que estás mirando, ir a su álbum o a cualquiera de sus artistas y abrirla en Spotify. La primera vez que
cambies una playlist, el navegador te pedirá aceptar ese permiso.

Con clic derecho sobre una playlist, o sobre su nombre cuando está abierta, puedes cambiarle el nombre o eliminarla. Si la
creó otra persona, solo se quita de tu biblioteca. Spotify guarda por 90 días las que eliminas, y puedes recuperarlas en la
página de tu cuenta.

Una canción elegida en el buscador suena sola y después Spotify sigue con otras parecidas. **Descubrir parecidas**, en el
menú, hace lo mismo desde cualquier parte. Para eso, **Autoplay** tiene que estar encendido en la configuración de la app
de Spotify. Si al terminar no sigue ninguna, Sonus te lo recuerda.

Al final de cada playlist que puedes cambiar hay cinco canciones para agregarle, con un botón **Agregar** en cada una.
Son otras canciones de sus mismos artistas, y cuando la playlist termina y Spotify sigue solo, las que él eligió. **Ver
otras** las cambia, sin repetir ninguna mientras queden nuevas.

En los ajustes puedes hacer que parta con el equipo, igualar el volumen entre canciones y elegir colores claros u
oscuros. Si no eliges, siguen a los del sistema.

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
| Sonus no aparece entre los dispositivos del celular | Revisa que esté en la misma red, que el firewall lo deje entrar (paso 4), que Spotify tenga el permiso «Dispositivos cercanos» (Android) o «Red local» (iPhone) y que no haya una VPN encendida. Si sigue igual, elígelo desde la app de Spotify del mismo computador |
| «Spotify no aceptó la conexión» al emparejar | La clave de Soloist tiene que ser de la misma cuenta Premium. Pulsa **Cambiar la clave** |
| «Sin conexión con Spotify, reintentando» | Nada: Sonus insiste solo durante 10 minutos y sigue donde iba |
| Se salta una canción | Spotify no la entregó en dos intentos. Sonus lo dice y sigue con la próxima |

## Seguridad

- Entras en la página de Spotify, en tu navegador. Sonus nunca ve tu contraseña.
- En Windows el permiso queda cifrado y ligado a tu cuenta. En Linux también, si tu distribución trae systemd 256 o más
  nuevo; si no, queda en un archivo que solo tu cuenta puede abrir. La clave de Soloist la guarda el propio motor.
- El motor se descarga directo de Spotify con una conexión cifrada. En Windows, además, solo se ejecuta si la firma digital
  es válida y es de Spotify AB.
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
- No tiene letras, ecualizador ni descarga para escuchar sin conexión.

## Quitarla

- **Windows:** en Configuración, **Aplicaciones instaladas**, busca Sonus y elige **Desinstalar**.
- **Linux:** en el menú de aplicaciones, clic derecho en Sonus y **Desinstalar Sonus**. O desde una terminal,
  `~/.local/bin/sonus --desinstalar`.

Cierra la app y borra el programa, el motor, tu permiso, la clave y los ajustes.

## Desarrollo

El código está en dos partes: `src/nucleo` es lógica pura, igual en todas partes, y `src/plataforma` es todo lo que toca
el sistema, con lo de Linux en `src/plataforma/linux`. Hay un Spotify de mentira para probar la app sin cuenta.

```sh
cargo test --lib                                                       # en Linux necesita Xvfb y setxkbmap
cargo build --release                                                  # la app, en Windows
cargo build --release --target x86_64-unknown-linux-musl --bin Sonus   # la app, en Linux

# Contra el Spotify de mentira. `herramientas/simulador/publicada.py` sirve para probar así la que se publica
cargo build --release --features simulacion --bin Sonus --example soloist_simulado
python herramientas/medir.py --app target/release/Sonus.exe --motor target/release/examples/soloist_simulado.exe
python3 herramientas/medir_linux.py --app target/release/Sonus --motor target/release/examples/soloist_simulado
```

Para sacar una versión nueva, lanza **Probar** y **Probar en Linux** en la pestaña Actions. Cada una compila en una máquina
real, corre las pruebas, usa la app como lo haría una persona y mide la memoria. La de Windows además revisa el ejecutable
con el antivirus, y la de Linux repite todo dentro de otras distribuciones. Dejan las cifras, las capturas y el ejecutable
en las ramas `medicion` y `medicion-linux`, y solo cambian el ejecutable si todo salió bien.

## Créditos

[Bacchi701](https://github.com/Bacchi701) tuvo la idea, decide cómo tiene que ser Sonus y lo prueba en sus equipos. El código
lo escribió [Claude](https://claude.com/claude-code), de Anthropic.
