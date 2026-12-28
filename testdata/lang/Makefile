# Builds the service.
CC ?= clang
OUT := build

ifeq ($(DEBUG),1)
CFLAGS += -g
endif

.PHONY: all clean
all: $(OUT)/billing

$(OUT)/billing: main.o
	$(CC) $(CFLAGS) -o $@ $^

clean:
	rm -rf $(OUT)
