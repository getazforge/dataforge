#!/bin/sh
# The image refuses tunnels. Its mod that allows them is downloaded on every new container, and
# without it the server starts all the same.
sed -i 's/^AllowTcpForwarding .*/AllowTcpForwarding yes/' /config/sshd/sshd_config
