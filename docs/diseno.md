# Diseño

Fecha: 26 de diciembre de 2026.

## Qué es y para qué

Una app de escritorio para Windows, de uso personal, que reemplaza a la app oficial de Spotify en el
día a día: biblioteca, buscador, controles y música en segundo plano desde la bandeja. Lo que la
distingue es que casi no gasta memoria.

Nombre: **Sonus**, «sonido» en latín. La versión 1.0 se llamó Chincol y tres cosas conservan ese nombre a
propósito, porque cambiarlas obligaría a configurar todo otra vez:

- la dirección `http://127.0.0.1:8898/chincol`, que está registrada en el panel de Spotify;
- el texto con que se cifra el permiso y el identificador con que se presenta el motor;
- la carpeta `%LOCALAPPDATA%\Chincol`, si ya existía. No se muda porque el permiso del firewall es para el motor en ese
  lugar. En un equipo nuevo la carpeta es `%LOCALAPPDATA%\Sonus`.

Al abrirse, Sonus cierra Chincol si está abierta y pasa a su nombre el inicio con Windows.

## Metas

| Situación | Máximo en total | De eso, la app |
|---|---|---|
| Ventana abierta, con música | 75 MB | 15 MB |
| En la bandeja, con música | 66 MB | 6 MB |
| En pausa más de 10 minutos | 6 MB | 6 MB |

"RAM" es la columna Memoria del Administrador de tareas (conjunto de trabajo privado), sumando todos
los procesos: la app, el motor y cualquier proceso que el motor abra.

### Lo que se midió

La app en un Windows Server 2025 real, con música simulada, 340 canciones guardadas y el recorrido completo
hecho antes de medir. Cada cifra es la mayor de todas las veces que se midió, en MB.

| Momento | Memoria | Contando lo compartido con otros programas | Todo lo que pidió, esté o no en la RAM |
|---|---:|---:|---:|
| Ventana recién usada | 7,3 | 27,2 | 8,4 |
| **Ventana abierta, con música** | **2,6** | 7,4 | 7,6 |
| **En la bandeja, con música** | **1,8** | 4,0 | 5,9 |
| Iniciada con Windows, en la bandeja | 0,1 | 0,2 | 1,9 |
| **En pausa más de 10 minutos** | **0,5** | 1,1 | 5,2 |

La última columna es la más exigente, porque no se puede bajar devolviendo memoria a Windows, y también
queda dentro de la meta.

El motor de verdad, encendido y sin cuenta, ocupa 0,3 MB en reposo. Mientras suena no se puede medir sin una
cuenta Premium, así que la meta no se deja al azar: Windows le hace respetar un tope de 56 MB. Se probó con un
motor que quería usar 150 MB y no pasó de 55,9.

Lo más que puede sumar todo sale de juntar los peores momentos de cada parte: 56 MB del motor, 3,2 MB de los dos
procesos que lo acompañan y la app recién usada. Son 67 MB con la ventana abierta y 62 MB en la bandeja.

## Caminos evaluados

| Camino | Qué cuesta | Decisión |
|---|---|---|
| Web Playback SDK dentro de WebView2 | Necesita un navegador completo: varios cientos de MB | Descartado, no cabe en la meta |
| librespot u otro cliente hecho con ingeniería inversa | Ligero, pero va contra las condiciones de Spotify y arriesga la cuenta | Descartado, no es seguro |
| **Soloist**, el reproductor oficial sin ventana | Hay que emparejarlo una vez y cada versión caduca a los 90 días | **Elegido** |

La app se escribe en **Rust con Win32 y GDI directos**. No hay navegador, ni motor de interfaz, ni
aceleración por GPU, porque cada uno de ellos cuesta más memoria que el presupuesto entero.

## Partes

```
 Sonus.exe                                          soloist.exe (de Spotify)
┌──────────────────────────────────────┐           ┌──────────────────────┐
│ hilo principal: ventana, bandeja,    │ WebSocket │ descarga, descifra y │
│ teclas multimedia, estado            │◄─────────►│ reproduce el audio   │
│ hilo del motor: lanza y vigila ──────┼──proceso─►│                      │
│ hilo de red: Web API y carátulas     │           └──────────────────────┘
└───────────────┬──────────────────────┘
                │ HTTPS (WinHTTP)
          api.spotify.com, accounts.spotify.com, imágenes
```

- `src/nucleo`: lógica pura, sin Windows. JSON, WebSocket, protocolo de Soloist, estado de la
  reproducción, modelos de la Web API, dibujo por software y armado de cada pantalla. Se prueba en
  cualquier sistema.
- `src/plataforma`: todo lo que toca Windows. HTTP, cifrado, inicio de sesión, motor, ventana,
  bandeja y medición de memoria.

Las órdenes de cada día (pausar, saltar, volumen, posición) van directas a Soloist por WebSocket. La
Web API solo se usa para lo que Soloist no sabe hacer: leer la biblioteca, buscar y empezar una lista
en una canción concreta.

## Instalación

No hay un instalador aparte. El mismo ejecutable, abierto desde cualquier otra carpeta, cierra la app si está abierta, se
copia a `%LOCALAPPDATA%\Programs\Sonus`, crea el acceso del menú Inicio y su ficha en Aplicaciones instaladas, y abre esa
copia. Uno más nuevo la actualiza; el mismo, o uno más antiguo, solo muestra la que ya está. Si no se puede instalar, la
app funciona desde donde se abrió. Todo queda en la cuenta de la persona, sin permisos de administrador.

`Sonus.exe --desinstalar`, que es lo que abre Windows, pregunta, cierra la app y borra todo: programa, motor, datos, acceso,
inicio con Windows y ficha. Un programa abierto no puede borrarse a sí mismo, así que esa última copia pasa a la carpeta
temporal, que Windows limpia.

## Cómo se gasta tan poco

1. **Sin navegador.** La ventana se dibuja por franjas de 64 píxeles sobre un búfer que se reutiliza.
   Ocupa lo mismo a 900 píxeles de ancho que en una pantalla 4K.
2. **La bandeja destruye la ventana.** Al cerrar no se esconde: se liberan listas, carátulas,
   tipografías y la conexión HTTPS. Queda un icono y un hilo esperando.
3. **Las listas se cargan por páginas** y las que quedan lejos se sueltan. Una lista de 10.000
   canciones ocupa lo mismo que una de 500.
4. **A los 10 minutos en pausa se cierra el motor.** Se guarda lista, canción, segundo, volumen,
   orden aleatorio y repetición. Al volver a dar a reproducir se retoma en el mismo punto.
5. **La memoria que ya no se usa se devuelve.** Un momento después de la última acción, la app y el motor le
   entregan a Windows lo que solo sirvió para arrancar o para dibujar.
6. **El motor tiene un tope que Windows hace respetar.** Al llegar, Windows saca lo que lleva más tiempo sin
   usarse y la música no se entera.

## Cuando algo no sale como se espera

**La cuenta suena en otro dispositivo.** Soloist refleja lo que pasa en toda la cuenta: si suena el celular, dice
«sonando» y aparte avisa que este equipo no es el activo. En ese estado cualquier orden le llegaría al celular,
así que la app no manda ninguna, muestra «Suena en otro dispositivo» y lo cuenta como pausa: a los 10 minutos el
motor se cierra igual. Al pulsar reproducir le pide a Soloist que tome la cuenta, y la música pasa tal como va.
El volumen que se elija mientras tanto queda guardado hasta ese momento.

**No se puede entrar a Spotify.** El WebSocket de Soloist solo dice que está fuera de la cuenta. El motivo queda en su
registro, que la app lee cada 4 segundos hasta que entra:

- Si no pudo conectarse, Soloist no lo vuelve a intentar. La app lo reinicia a los 5, 10, 20, 40 y 60 segundos, y
  después cada minuto. A los 10 minutos se detiene y lo dice. En la bandeja y sin música pendiente no insiste.
- Si ya no tiene ninguna cuenta guardada, pide emparejar otra vez.
- Si lo rechazan mientras se empareja, casi siempre es porque la clave es de otra cuenta, y lo dice.

**La canción pedida no es la que suena.** Soloist a veces abre una lista por la primera canción, o no logra abrir
«Canciones que te gustan». La app vigila qué empieza a sonar y prueba de tres maneras: la lista, las canciones
sueltas y solo esa canción.

**El motor se pega.** Si una canción no carga en 25 segundos, o debió terminar hace 10, la app le pregunta al motor
cómo va y mira su registro, donde anota el avance cada 10 segundos. Si avanza, lo que estaba corrido era el reloj de
la app y solo lo corrige. Si no, lo reinicia y retoma donde se quedó. Si se pega de nuevo en la misma canción, la salta.

**El equipo se suspende.** Windows lo avisa un par de segundos antes: la música se pausa, para que no parta sola al
abrir el computador, y el tiempo dormido no cuenta. En los portátiles con suspensión moderna Windows solo
avisa a quien se lo pide. La app no lo pide, porque ahí el aviso podría llegar también cuando solo se apaga la
pantalla, y cortaría la música sin razón.

## Seguridad

| Qué podría pasar | Qué lo impide |
|---|---|
| Que alguien vea tu contraseña | Entras en la página de Spotify, en tu navegador. La app solo recibe un permiso |
| Que otro programa se quede con ese permiso cuando llega | PKCE, un sello distinto en cada intento y una dirección que solo atiende a este equipo |
| Que alguien copie la carpeta de datos | El permiso va cifrado con DPAPI, ligado a tu cuenta de Windows. El de corta duración vive solo en memoria |
| Que el motor descargado no sea el de Spotify | Solo se ejecuta si la firma digital es válida, no está revocada y es de Spotify AB |
| Que otro proceso vea la clave de Soloist | Se entrega por la entrada del programa, nunca en la línea de órdenes, y la app no guarda copia |
| Que una página web maneje la música | El puerto del motor no pide clave ni mira quién llama, y eso no se puede cambiar. Por eso atiende en una dirección al azar entre 16 millones que solo existen dentro del equipo: probar los puertos de `127.0.0.1` no encuentra nada |
| Que una respuesta mal armada tome el control | Rust con límites de tamaño y de profundidad en todo lo que se lee. Las carátulas se decodifican solo si vienen de servidores de Spotify |
| Que alguien espíe o cambie lo que viaja | Solo TLS 1.2 o 1.3, solo dominios de Spotify, sin redirecciones, cookies ni credenciales de Windows |
| Que un programa cuele una biblioteca falsa | Solo se cargan bibliotecas de la carpeta del sistema y firmadas por Microsoft |
| Que el motor quede suelto | Corre dentro de un objeto de trabajo: si la app muere, Windows lo cierra |
| Que borrar no borre | «Desconectar y borrar mis datos» espera a que el motor suelte sus archivos, borra y comprueba, también en la carpeta del otro nombre si quedó de antes. Si algo queda, lo dice. Lo que Spotify responda después a un pedido anterior se descarta |

Sin telemetría, sin permisos de administrador y con una sola dependencia externa en tiempo de ejecución
además de las definiciones de Windows: el lector de JPEG. El registro de errores de la app nunca incluye
permisos, claves ni lo que suena. El que escribe el motor sí nombra las canciones: queda solo en tu equipo y
empieza de cero cada vez que el motor se enciende.

Lo que ninguna app puede evitar es que un programa malicioso que ya corre con tu cuenta de Windows haga lo
mismo que puedes hacer tú.

## Reglas de Spotify que marcan el diseño

- Uso personal y sin fines comerciales, sin redistribuir Soloist ni compartir claves: cada persona crea las suyas.
- No puede parecerse a Spotify en nombre, colores ni forma.
- Siempre que suena algo se ven carátula, datos, el logo de Spotify y un enlace para abrirlo allí.
- Las carátulas no se recortan ni se tapan.
- Se puede desconectar la cuenta y eso borra todos los datos.

## Aspecto

Blanco y negro, para que el único color de la ventana sea el de las carátulas. El elemento propio es **la barra**: ocupa todo
el ancho de abajo y es a la vez reproductor y línea de tiempo. Se llena de izquierda a derecha con la canción, una marca
señala el punto exacto y cualquier parte libre sirve para saltar ahí. Va siempre al revés que la ventana: negra sobre
claro y clara sobre negro.

| Papel | Claro | Oscuro |
|---|---|---|
| Biblioteca | `#F4F4F4` | `#000000` |
| Lista abierta | `#FFFFFF` | `#0B0B0C` |
| Texto y acento | `#111112` | `#F5F5F5` |
| Texto secundario | `#5C5C60` | `#A6A6AB` |
| Barra, lo que falta | `#161617` | `#F1F1F2` |
| Barra, lo que ya sonó | `#3D3D40` | `#C9C9CC` |

Sin color, lo que suena se reconoce por la forma: tres barras en lugar del número, y la fila rellena. Los colores siguen
a Windows, salvo que en los ajustes se elija uno.

Toda la letra es Segoe UI, la de Windows: no hay que cargar otra ni incluirla en el ejecutable.

## Fuera de alcance

Letras, podcasts como sección propia, edición de playlists, ecualizador y reproducción sin conexión.
