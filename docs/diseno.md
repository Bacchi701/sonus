# Diseño

Fecha: 26 de diciembre de 2026. La versión para Linux es del 28. Lo que sigue habla de Windows, donde nació la app; lo que
en Linux es distinto está en [su propia parte](#en-linux).

## Qué es y para qué

Una app de escritorio para Windows y Linux, de uso personal, que reemplaza a la app oficial de Spotify en el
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
los procesos: la app, el motor y cualquier proceso que el motor abra. En Linux se cuenta lo mismo, como se explica más abajo.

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

Lo que pasa al tocar algo se midió con un motor imitado, que con cada orden vuelve a usar sus 26 MB. En siete minutos,
con un toque o una canción nueva cada medio minuto, ocupó 9,0 MB de promedio. Hasta la 1.4.3 eran 18,7, porque solo se le
pedía la memoria 20 segundos después de empezar una canción. En la bandeja, con una canción por minuto, fueron 13,5 en vez
de 26,8. Si gastan más procesador, él o la app, fue tan poco que no se pudo medir. Cuánto vuelve a usar el motor de verdad,
no se sabe.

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

- `src/nucleo`: lógica pura, sin nada del sistema. JSON, WebSocket, protocolo de Soloist, estado de la
  reproducción, modelos de la Web API, dibujo por software y armado de cada pantalla. Es igual en Windows y en Linux.
- `src/plataforma`: todo lo que toca el sistema. HTTP, cifrado, inicio de sesión, motor, ventana,
  bandeja y medición de memoria. Los módulos que cambian tienen su versión de Linux en `src/plataforma/linux`, con las
  mismas funciones.

Las órdenes de cada día (pausar, saltar, volumen, posición) van directas a Soloist por WebSocket. La
Web API solo se usa para lo que Soloist no sabe hacer: leer la biblioteca, buscar y empezar una lista
en una canción concreta.

## Canciones parecidas y playlists

Las recomendaciones de la Web API están cerradas para apps nuevas, así que las parecidas las elige Spotify con Autoplay, su
reproducción automática. Eso solo ocurre si el motor abre la canción por sí sola: una lista de canciones sueltas mandada
por la Web API se detiene al terminar. Por eso una canción del buscador y «Descubrir parecidas» van directo a Soloist.

Spotify elige lo que sigue recién cuando la canción termina. Hasta entonces la cola sale vacía y «Siguiente» no tendría a
dónde ir: en ese caso Sonus salta al último segundo. Tampoco puede quedar puesto «Repetir», porque la canción no
terminaría nunca. Si a los 8 segundos de terminar no ha seguido ninguna, la app dice que hay que revisar Autoplay.

Para que el menú diga «Guardar» o «Quitar» sin demora, la app pregunta de una vez por las canciones que están a la vista,
hasta 40 por consulta. Las playlists que se ofrecen son las propias y las colaborativas. Después de un cambio, la que está
abierta se vuelve a leer sin perder el lugar, y la biblioteca lee todas las playlists para tener bien las cantidades.

Cómo se llama una playlist nueva, qué nombre ponerle a otra y si de verdad se elimina se pregunta dentro de la misma
ventana, en un cuadro dibujado encima de lo demás. No hay otra ventana ni otro campo de texto: el del buscador se muda al
cuadro mientras está abierto. Entre letra y letra solo se dibuja ese campo.

El nombre nuevo, o la falta de la eliminada, se ve antes de que Spotify conteste. Si no acepta el cambio, vuelve a quedar
como estaba y la app dice por qué. Por un minuto vale más lo que se hizo aquí que lo que se lea, porque esa lectura pudo
salir antes del cambio. Spotify no tiene cómo borrar una playlist: la da por eliminada cuando quien la creó la saca de su
biblioteca, y eso es lo que hace Sonus.

Al final de una playlist que se puede cambiar se ofrecen cinco canciones para agregarle. La lista «Recomendadas» de
Spotify tampoco está abierta a apps personales, así que salen de dos partes:

- Mientras la playlist no termina, del buscador: otras canciones de tres de sus artistas, elegidos al azar. Quien más se
  repite en la playlist sale más. No se busca nada hasta que el final está a la vista.
- Cuando termina y Autoplay sigue solo, del motor: las que eligió Spotify reemplazan a las anteriores. La cola se consulta
  una vez por canción, y solo si esa playlist está abierta en su final. Recién elegidas pueden venir sin nombre: se
  pregunta una vez más, a los 1,5 segundos.

No se ofrece ninguna que ya esté en la playlist. Sonus tiene en memoria hasta 500 canciones de la que está abierta, así que
en una más larga se puede colar una repetida. Con «Agregar» otra ocupa el lugar, y el final queda donde se estaba mirando
aunque la playlist crezca.

«Ver otras» tampoco repite: de cada una que pasó se guardan su dirección y una huella, igual para todas las versiones
de una canción. Spotify entrega unas diez, y después de ellas se sigue con las de los artistas. De cada artista se
recorren hasta 200 resultados del buscador. Cuando no queda ninguna, la app lo dice y el botón pasa a ser «Volver a
empezar».

Las parecidas, «Siguiente» y los cambios en las playlists se probaron con el Spotify de mentira en los dos sistemas y, en
Windows, también con una cuenta de verdad.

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
   entregan a Windows lo que solo sirvió para arrancar, para dibujar o para empezar una canción. Con cada cosa que se
   toca, como el volumen o la aguja, el motor puede volver a ocupar de golpe lo que había devuelto, así que se le pide de
   nuevo a los 5 segundos de la última.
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

**Falta un permiso.** Quien entró antes de la 1.4.0 no le dio permiso a Sonus para cambiar playlists. Se pide la primera
vez que hace falta, sin salir de la cuenta: el cambio espera y se hace solo cuando la persona acepta. Si no acepta, la
playlist queda igual y todo lo demás sigue funcionando.

**El motor se pega.** Si una canción no carga en 25 segundos, o debió terminar hace 10, la app le pregunta al motor
cómo va y mira su registro, donde anota el avance cada 10 segundos. Si avanza, lo que estaba corrido era el reloj de
la app y solo lo corrige. Si no, lo reinicia y retoma donde se quedó. Si se pega de nuevo en la misma canción, la salta.

**El equipo se suspende.** Windows lo avisa un par de segundos antes: la música se pausa, para que no parta sola al
abrir el computador, y el tiempo dormido no cuenta. En los portátiles con suspensión moderna Windows solo
avisa a quien se lo pide. La app no lo pide, porque ahí el aviso podría llegar también cuando solo se apaga la
pantalla, y cortaría la música sin razón.

## En Linux

Es la misma app: las decisiones, las pantallas y los textos salen del mismo núcleo. Se hizo pensando en CachyOS con KDE
Plasma, sin nada que la amarre a esa distribución.

| Pieza | En Windows | En Linux |
|---|---|---|
| Ventana | Win32 | Wayland, y X11 donde no lo hay |
| Dibujo de las letras | GDI, con Segoe UI | Uno propio, con la letra que use el escritorio |
| Conexión | WinHTTP | rustls, con los certificados del sistema |
| Bandeja y su menú | Win32 | StatusNotifierItem, que es lo que usan Plasma y casi todos los paneles |
| Teclas multimedia | Win32 | MPRIS, que además muestra la canción en el panel del escritorio |
| Permiso guardado | DPAPI | systemd 256 o más nuevo. Si no está, un archivo que solo abre la cuenta |
| Que el motor no quede suelto | Objeto de trabajo | El núcleo lo cierra si la app muere, y una marca en su entorno permite encontrar a sus ayudantes |
| Carpeta del programa | `%LOCALAPPDATA%\Programs\Sonus` | `~/.local/bin/sonus` |
| Datos | `%LOCALAPPDATA%\Sonus` | `~/.local/share/sonus` y `~/.cache/sonus` |

**Un solo ejecutable para todas las distribuciones.** Se compila con musl y no pide ninguna biblioteca, así que no hay un
paquete por distribución. GTK y Qt quedaron fuera por lo mismo que en Windows no hay un motor de interfaz: ocupan más que
toda la app. La ventana, la bandeja, los controles multimedia, los avisos y los menús hablan directo con el escritorio, y
lo que un escritorio no tenga simplemente no aparece.

**Instalarse** es igual que en Windows: el mismo archivo, abierto desde cualquier carpeta, se copia a su lugar, queda en el
menú de aplicaciones con su icono y sigue desde ahí. Uno más nuevo la actualiza, y la ficha del menú trae las opciones de
salir y desinstalar.

**Sin bandeja.** GNOME no muestra esos iconos sin una extensión. Ahí, al cerrar la ventana con música la app sigue y lo
avisa una vez, y abrirla de nuevo trae la ventana. En pausa termina, para no quedar abierta donde nadie la ve.

**El cortafuegos.** La primera vez, el celular busca al motor en la red de la casa y lo llama. En Windows el sistema pregunta
si lo deja pasar; en Linux los cortafuegos lo bloquean callados, y CachyOS y openSUSE los traen encendidos. El motor atiende
en un puerto distinto cada vez, así que no sirve dejar una regla fija. Sonus mira si ufw o firewalld están activos y escribe
la orden exacta, que abre ese puerto por una hora y lo cierra sola. La persona la pega en una terminal y ve lo que hace:
Sonus nunca pide la contraseña de administrador. Si el motor vuelve a partir y cambia de puerto, el asistente dice que la
orden copiada ya no sirve. Con ufw la regla va directo a la memoria: lo que se abre con `ufw allow` queda guardado, y
seguiría abierto si el equipo se apaga antes de la hora.

Al emparejar desde la app de Spotify del mismo equipo no hay que abrir nada. El celular además necesita el permiso para
buscar equipos en la red, que en Android se llama «Dispositivos cercanos» y en iPhone «Red local»: sin él, Sonus no aparece
en su lista.

**El permiso.** Donde hay un chip TPM, systemd lo usa, y contestar puede tomarle varios segundos. Por eso solo se le pide una
llave, con la que la app cifra el permiso cada vez que Spotify lo renueva, y solo la primera vez que se abre desde que se
enciende el equipo. Entre una apertura y otra queda en el llavero que el núcleo le guarda a cada cuenta, que se pierde al
apagar: no se la muestra a nadie nuevo, porque a cualquier programa de la misma cuenta systemd también se la entregaría. Se lee
cuando hace falta la primera lista, con la ventana ya abierta.

**La memoria** cuenta lo mismo que en Windows: los datos que cada proceso tiene en la RAM. Quedan fuera las copias de lo que
está en el disco, como el propio programa, porque el sistema las suelta solo cuando le falta memoria. La imagen de la ventana sí
cuenta, a medias con el escritorio. El Monitor del sistema de Plasma suma además esas copias, repartidas entre los programas que
las usan (PSS), así que muestra más, y la app lo dice en la página de consumo.

Medida en Plasma 6.8 con el mismo archivo que se publica y música simulada, en MB. Cada cifra es la mayor que se vio en ese
momento:

| Momento | La app | En el Monitor de Plasma |
|---|---:|---:|
| La primera vez, mientras llegan todas las carátulas | 4,5 | 13,4 |
| Ventana recién usada | 5,7 | 10,0 |
| **Ventana abierta, con música** | **5,1** | 8,8 |
| **En la bandeja, con música** | **0,6** | 3,0 |
| **En pausa más de 10 minutos** | **0,5** | 2,7 |

De lo que ocupa con la ventana abierta, 2,6 MB son la imagen de la ventana y el resto, datos. La letra no pesa: se lee del archivo
que ya usan los demás programas. En la bandeja, cuando lleva 8 segundos sin nada que hacer, la app suelta además las partes del
programa que usó, que solo ve el Monitor de Plasma: vuelven solas cuando hacen falta, sin pasar por el disco.

El tope que Windows le pone al motor aquí no sirve, porque Linux detiene al programa que lo pasa mientras le busca memoria, y
la música se cortaría. En vez de eso se aparta lo que no usa. En un equipo real con CachyOS, el motor guardaba 26 MB de datos
mientras sonaba la música y en diez segundos usaba menos de 5. Sonus mira cuáles no tocan él y el motor, y le pide al núcleo que
los guarde comprimidos en la RAM, si el sistema tiene zram, como CachyOS y Fedora. Nunca van a un disco, porque lo que hiciera
falta para seguir sonando tendría que esperarlo. Windows hace lo mismo: lo comprimido sigue ocupando algo, pero ya no se le
cuenta al programa. En ese equipo, 22 MB ocupaban 10.

Lo hace al abrir y cerrar la ventana, al empezar cada canción, y cuando el motor crece 8 MB por otra razón, a lo más cada dos
minutos. Si con dos veces seguidas no baja, eso es lo que necesita y no se lo molesta más.

Cada vez son dos vueltas. La primera mira 6 segundos y termina a los 7 y medio de empezar la canción: saca lo que el motor usó
solo para partir. La segunda mira 16, termina a los 25 y medio, y saca lo que quedaba de la canción anterior. Mirar menos sale
caro: el motor repite parte de lo suyo cada 5 segundos, y lo que se le quita antes de tiempo vuelve enseguida. Se pide por
partes, con pausas, porque quien elige qué apartar es el núcleo, y solo respeta de verdad lo que ha visto usarse dos veces: una
por pedido.

| Los datos del motor, con Sonus en su propio grupo de procesos | Antes | Después |
|---|---:|---:|
| El de Spotify, sin cuenta, recién encendido | 5,0 | 0,2 |
| El mismo, después de hacerlo crecer | 21,3 | 0,2 |
| Uno simulado que usa la memoria como en ese equipo, al empezar la primera canción | 27 | 9 |
| El simulado, al cambiar de canción | 12 | 8 |

**Las copias del disco no se tocan.** El programa del motor mide 35 MB, y al partir y con cada canción lo recorre casi entero.
Hasta la 1.3.3 también se soltaban, porque la app mostraba la misma cifra que el Monitor de Plasma. No ahorraba memoria, porque
el sistema las guarda igual por si vuelven a hacer falta, y había que leerlas otra vez del disco. Con el núcleo de CachyOS, un
motor imitado y siete canciones en dos minutos, dejar de hacerlo bajó lo leído de unos 230 MB a unos 20, y el procesador que
gasta Sonus en esto, de 1,3 segundos a entre 0,6 y 0,9.

El motor parte además con las páginas grandes apagadas, porque CachyOS reparte la memoria de a 2 MB aunque se use una parte.

**El procesador.** Con una canción sonando y sin tocar nada, la ventana despierta una vez por segundo para mover el avance.
Arma la escena, la compara con la que está a la vista y pinta solo la diferencia: la franja que avanzó y la hora. Lo mismo hace
con cada aviso del motor, que manda varios por canción. Y para medir la memoria no busca los procesos del motor entre todos los
del equipo cada vez: los recuerda. Así gasta 0,4 milésimas de segundo por segundo con 100 programas abiertos o con 400, y en
cualquier tamaño de ventana. La 1.4.2, que no lo hacía, gastaba entre 1 y 3.

Apartar solo se puede en un grupo de procesos propio, que es como abren los programas Plasma y GNOME, y con un núcleo 6.16 o
más nuevo: los anteriores no saben elegir solo datos. En Cinnamon, XFCE o MATE todos comparten un grupo, y la app no toca la
memoria de los demás. Donde no se puede, el motor queda como está.

**Lo que no cubre.** La escritura de chino, japonés o coreano con un método de entrada, las pantallas táctiles en Wayland y
los equipos que no son x86 de 64 bits. En XFCE y MATE no siempre se sabe si el tema es oscuro, así que ahí puede hacer falta
elegirlo en los ajustes.

## Seguridad

| Qué podría pasar | Qué lo impide |
|---|---|
| Que alguien vea tu contraseña | Entras en la página de Spotify, en tu navegador. La app solo recibe un permiso |
| Que otro programa se quede con ese permiso cuando llega | PKCE, un sello distinto en cada intento y una dirección que solo atiende a este equipo |
| Que alguien copie la carpeta de datos | El permiso va cifrado con DPAPI, ligado a tu cuenta de Windows. En Linux, con una llave que systemd solo le entrega a tu cuenta en ese equipo; donde no está, nadie más que tu cuenta abre el archivo, pero una copia sí se podría leer. El de corta duración vive solo en memoria |
| Que el motor descargado no sea el de Spotify | Solo se ejecuta si la firma digital es válida, no está revocada y es de Spotify AB. Si en la descarga viene un enlace en lugar del programa, no se instala. El de Linux no viene firmado: ahí la garantía es la conexión cifrada con el servidor de Spotify |
| Que otro proceso vea la clave de Soloist | Se entrega por la entrada del programa, nunca en la línea de órdenes, y la app no guarda copia |
| Que una página web maneje la música | El puerto del motor no pide clave ni mira quién llama, y eso no se puede cambiar. Por eso atiende en una dirección al azar entre 16 millones que solo existen dentro del equipo: probar los puertos de `127.0.0.1` no encuentra nada. Si un arranque falla, el siguiente prueba con `127.0.0.1` por si esa versión del motor no acepta otra, y después se vuelve al azar |
| Que la música salga en otro equipo con Sonus | Los dos se llaman igual en la lista de Spotify. Se reconoce al de aquí comparando dónde dice la lista que suena la cuenta con lo que dice el motor, y si no alcanza, primero se trae la cuenta a este equipo |
| Que se publique otro ejecutable que el revisado | Se aparta apenas se compila y se revisa, antes de instalar lo que usan las mediciones, que va con versión y huella fijas |
| Que una respuesta mal armada tome el control | Rust con límites de tamaño y de profundidad en todo lo que se lee. Las carátulas se decodifican solo si vienen de servidores de Spotify |
| Que alguien espíe o cambie lo que viaja | Solo TLS 1.2 o 1.3, solo dominios de Spotify, sin redirecciones, cookies ni credenciales de Windows |
| Que un programa cuele una biblioteca falsa | Solo se cargan bibliotecas de la carpeta del sistema y firmadas por Microsoft. En Linux la app no carga ninguna |
| Que el motor quede suelto | Corre dentro de un objeto de trabajo: si la app muere, Windows lo cierra. En Linux lo cierra el núcleo |
| Que borrar no borre | «Desconectar y borrar mis datos» espera a que el motor suelte sus archivos, borra y comprueba, también en la carpeta del otro nombre si quedó de antes. Si algo queda, lo dice. Lo que Spotify responda después a un pedido anterior se descarta |
| Que no se mezclen dos cuentas | Cada cambio pendiente recuerda con qué permiso se pidió. Si se entra de nuevo antes de que salga, no se envía. Lo que llegue tarde de la cuenta anterior no se guarda ni se muestra. Tras «Cambiar», hasta que se entre de nuevo no se guarda ninguna canción, tampoco si se sigue sin biblioteca |

Sin telemetría, sin permisos de administrador y, en Windows, con una sola dependencia externa en tiempo de ejecución
además de las definiciones del sistema: el lector de JPEG. En Linux se suman las que hacen lo que Windows ya trae: la conexión
cifrada, las letras, el teclado, los protocolos de Wayland y de X11 y el lector de PNG. Todas van con la versión fija. El
registro de errores de la app nunca incluye
permisos, claves ni lo que suena. El que escribe el motor sí nombra las canciones: queda solo en tu equipo y
empieza de cero cada vez que el motor se enciende.

Lo que ninguna app puede evitar es que un programa malicioso que ya corre con tu cuenta haga lo mismo que puedes hacer tú.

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

Toda la letra es la del sistema: Segoe UI en Windows y la que tenga el escritorio en Linux. No hay que incluir ninguna en el
ejecutable.

## Fuera de alcance

Letras, podcasts como sección propia, cambiar el orden de una playlist, ecualizador y reproducción sin conexión.
